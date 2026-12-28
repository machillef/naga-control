use std::{
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
#[cfg(target_os = "linux")]
mod bluez;
#[cfg(target_os = "linux")]
pub use bluez::Session;
#[cfg(windows)]
use windows::{
    Devices::{
        Bluetooth::{BluetoothLEDevice, GenericAttributeProfile::*},
        Enumeration::DeviceInformation,
    },
    Foundation::TypedEventHandler,
    Storage::Streams::{DataReader, DataWriter, IBuffer},
    core::GUID,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[cfg(windows)]
fn bytes(b: &IBuffer) -> windows::core::Result<Vec<u8>> {
    let mut data = vec![0; b.Length()? as usize];
    DataReader::FromBuffer(b)?.ReadBytes(&mut data)?;
    Ok(data)
}
#[cfg(windows)]
fn check(status: GattCommunicationStatus) -> Result<()> {
    if status != GattCommunicationStatus::Success {
        if status == GattCommunicationStatus::Unreachable {
            return Err("Mouse asleep or out of range".into());
        }
        return Err(format!("Bluetooth error {}", status.0).into());
    }
    Ok(())
}
fn remaining(end: Instant) -> Result<Duration> {
    end.checked_duration_since(Instant::now())
        .ok_or_else(|| mpsc::RecvTimeoutError::Timeout.into())
}

#[cfg(windows)]
fn wait_for<T: windows::core::RuntimeType + Send + 'static>(
    end: Instant,
    start: impl FnOnce() -> windows::core::Result<windows_future::IAsyncOperation<T>>,
) -> Result<T> {
    remaining(end)?;
    let op = start()?;
    let (tx, rx) = mpsc::channel();
    op.when(move |result| {
        let _ = tx.send(result);
    })?;
    match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        Ok(result) => Ok(result?),
        Err(e) => {
            let _ = op.Cancel();
            Err(e.into())
        }
    }
}

fn request_header(key: [u8; 4], payload: &[u8]) -> [u8; 8] {
    static ID: AtomicU8 = AtomicU8::new(48);
    let id = ID.fetch_add(1, Ordering::Relaxed);
    [
        id,
        payload.len() as u8,
        0,
        0,
        key[0],
        key[1],
        key[2],
        key[3],
    ]
}
#[cfg(windows)]
fn exchange(
    end: Instant,
    tx: &GattCharacteristic,
    rx: &mpsc::Receiver<Vec<u8>>,
    key: [u8; 4],
    payload: &[u8],
) -> Result<Vec<u8>> {
    let header = request_header(key, payload);
    let id = header[0];
    while rx.try_recv().is_ok() {
        remaining(end)?;
    }
    for part in std::iter::once(header.as_slice()).chain(payload.chunks(20)) {
        let w = DataWriter::new()?;
        w.WriteBytes(part)?;
        check(wait_for(end, || {
            tx.WriteValueWithOptionAsync(&w.DetachBuffer()?, GattWriteOption::WriteWithResponse)
        })?)?;
    }
    receive(rx, id, end.min(Instant::now() + Duration::from_secs(3)))
}
#[cfg(any(test, windows))]
fn receive(rx: &mpsc::Receiver<Vec<u8>>, id: u8, end: Instant) -> Result<Vec<u8>> {
    receive_packets(id, || Ok(rx.recv_timeout(remaining(end)?)?))
}
fn receive_packets(id: u8, mut next: impl FnMut() -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    let len = loop {
        let h = next()?;
        if !matches!(h.len(), 8 | 20) || h[0] != id {
            continue;
        }
        if h[7] != 2 {
            return Err(format!("Mouse status {}", h[7]).into());
        }
        break h[1] as usize;
    };
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        data.extend(next()?);
    }
    data.truncate(len);
    Ok(data)
}
#[cfg(windows)]
pub struct Session {
    mouse: BluetoothLEDevice,
    _service: GattDeviceService,
    tx: GattCharacteristic,
    notify: GattCharacteristic,
    token: i64,
    rx: mpsc::Receiver<Vec<u8>>,
    cached: Option<State>,
}
#[cfg(windows)]
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.notify.RemoveValueChanged(self.token);
    }
}
#[cfg(windows)]
impl Session {
    fn connect(end: Instant) -> Result<Self> {
        let filter = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        let mut paired = wait_for(end, || DeviceInformation::FindAllAsyncAqsFilter(&filter))?
            .into_iter()
            .filter(|d| d.Name().is_ok_and(|s| s == "Naga V3 Pro"));
        let info = paired.next().ok_or("Pair Naga V3 Pro first")?;
        if paired.next().is_some() {
            return Err("Multiple paired Naga mice".into());
        }
        let mouse = wait_for(end, || BluetoothLEDevice::FromIdAsync(&info.Id()?))?;
        let vendor = 0x52401523_f97c_7f90_0e7f_6c6f4e36db1c;
        let services = wait_for(end, || {
            mouse.GetGattServicesForUuidAsync(GUID::from_u128(vendor))
        })?;
        check(services.Status()?)?;
        let services = services.Services()?;
        if services.Size()? == 0 {
            return Err("Naga control service missing. Check Bluetooth pairing.".into());
        }
        let service = services.GetAt(0)?;
        let get = |id| -> Result<GattCharacteristic> {
            let chars = wait_for(end, || {
                service.GetCharacteristicsForUuidAsync(GUID::from_u128(id))
            })?;
            check(chars.Status()?)?;
            let chars = chars.Characteristics()?;
            if chars.Size()? == 0 {
                return Err("Naga control characteristic missing. Check Bluetooth pairing.".into());
            }
            Ok(chars.GetAt(0)?)
        };
        let tx = get(vendor + (1 << 96))?;
        let notify = get(vendor + (2 << 96))?;
        let (sender, rx) = mpsc::channel();
        let token = notify.ValueChanged(&TypedEventHandler::<
            GattCharacteristic,
            GattValueChangedEventArgs,
        >::new(move |_, args| {
            if let Some(a) = args.as_ref() {
                let _ = sender.send(bytes(&a.CharacteristicValue()?)?);
            }
            Ok(())
        }))?;
        let link = Self {
            mouse,
            _service: service,
            tx,
            notify,
            rx,
            token,
            cached: None,
        };
        check(wait_for(end, || {
            link.notify
                .WriteClientCharacteristicConfigurationDescriptorAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::Notify,
                )
        })?)?;
        Ok(link)
    }
    pub fn run(
        session: &mut Option<Self>,
        job: Job,
        trace: &mut Vec<(String, f64)>,
        partial: &mut Option<Light>,
    ) -> Result<State> {
        let end = Instant::now() + Duration::from_secs(15);
        if session.is_none() && job.edit.is_some() {
            return Err("Refresh before changing settings.".into());
        }
        if session.is_none() {
            let start = Instant::now();
            let connection = Self::connect(end);
            trace.push(("Connect".into(), start.elapsed().as_secs_f64() * 1000.));
            *session = Some(connection?);
        }
        let link = session.as_mut().unwrap();
        let address = link.mouse.BluetoothAddress()?;
        if let Some(Edit::Button(expected, ..)) = job.edit
            && address != expected
        {
            return Err("Mouse changed. Refresh first.".into());
        }
        let mut writing = false;
        let mut result = process(job, link.cached, partial, |key, body| {
            writing |= !body.is_empty();
            let t = Instant::now();
            let result = exchange(end, &link.tx, &link.rx, key, body);
            trace.push((
                match key {
                    [5, 129, ..] => "Battery".into(),
                    [5, 132, ..] => "Sleep timer".into(),
                    [5, 4, ..] => "Save sleep timer".into(),
                    [11, 132, ..] => "DPI stages".into(),
                    [11, 4, ..] => "Save DPI".into(),
                    [8, 132, ..] => format!("Button {}", key[3]),
                    [8, 4, ..] => "Save button".into(),
                    [16, k, _, led] => format!(
                        "{} {}",
                        match led {
                            1 => "Wheel",
                            4 => "Logo",
                            _ => "Panel",
                        },
                        match k {
                            131 => "effect",
                            133 => "level",
                            3 => "set RGB",
                            _ => "set level",
                        }
                    ),
                    _ => format!("{key:02X?}"),
                },
                t.elapsed().as_secs_f64() * 1000.,
            ));
            result
        });
        match &mut result {
            Ok(state) => {
                state.address = address;
                link.cached = Some(*state)
            }
            Err(e) => {
                *session = None;
                if partial.is_some() {
                    return Err(
                        format!("Lighting verified. Another zone could not be read: {e}").into(),
                    );
                }
                if writing
                    && e.downcast_ref::<mpsc::RecvTimeoutError>()
                        == Some(&mpsc::RecvTimeoutError::Timeout)
                {
                    return Err(
                        "Bluetooth timeout. Write outcome unknown. Refresh before retrying.".into(),
                    );
                }
            }
        }
        result
    }
}

pub const ZONES: [u8; 3] = [1, 4, 5];
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub effect: [u8; 10],
    pub brightness: u8,
}
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub address: u64,
    pub receiver: bool,
    pub battery: u8,
    pub sleep_minutes: Option<u16>,
    pub table: Option<Table>,
    pub top: [Binding; 2],
    pub lights: [Light; 3],
    pub binding: Binding,
}
#[derive(Clone, Copy, Debug)]
pub enum Edit {
    Dpi(Table, Table),
    Sleep(u16, u16),
    Select,
    Pair([Binding; 2], [[u8; 7]; 2]),
    Rgb(usize, Light, Light),
    Button(u64, Binding, Binding),
}
#[derive(Clone, Copy, Debug)]
pub struct Job {
    pub slot: u8,
    pub edit: Option<Edit>,
}
impl Light {
    pub fn preset(self) -> [u8; 8] {
        let [mode, direction, speed, _, r, g, b, ..] = self.effect;
        [1, mode, self.brightness, r, g, b, direction, speed]
    }
    pub fn from_preset(data: &[u8]) -> Option<Self> {
        let (mode, brightness, r, g, b, direction, speed) = match *data {
            [m, level, r, g, b] => (m, level, r, g, b, 1, 40),
            [1, m, level, r, g, b, dir, speed] => (m, level, r, g, b, dir, speed),
            _ => return None,
        };
        let effect = match mode {
            1 => [1, 0, 0, 1, r, g, b, 0, 0, 0],
            4 if matches!(direction, 1 | 2) => [4, direction, speed, 0, 0, 0, 0, 0, 0, 0],
            0 | 3 => [mode, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            _ => return None,
        };
        Some(Self { effect, brightness })
    }
    pub fn equivalent(&self, other: &Self) -> bool {
        self.brightness == other.brightness
            && self.effect[0] == other.effect[0]
            && match self.effect[0] {
                0 | 3 => true,
                1 => self.effect[4..7] == other.effect[4..7],
                4 => self.effect[1..3] == other.effect[1..3],
                _ => self.effect == other.effect,
            }
    }
}
type SendPacket<'a> = dyn FnMut([u8; 4], &[u8]) -> Result<Vec<u8>> + 'a;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Binding {
    pub live: [u8; 7],
    pub stored: [u8; 7],
}
impl Binding {
    pub fn both(value: [u8; 7]) -> Self {
        Self {
            live: value,
            stored: value,
        }
    }
}
const LIVE: u8 = 0;
const STORED: u8 = 1;

fn binding(send: &mut SendPacket, slot: u8) -> Result<Binding> {
    let mut read = |target| -> Result<[u8; 7]> {
        let v = send([8, 132, target, slot], &[])?;
        if v.len() != 16 || v[0] != slot || v[1] != 0 {
            return Err("Unexpected button response".into());
        }
        Ok(std::array::from_fn(|i| v[2 + 2 * i]))
    };
    Ok(Binding {
        live: read(LIVE)?,
        stored: read(STORED)?,
    })
}
fn write_button(send: &mut SendPacket, slot: u8, old: Binding, new: Binding) -> Result<()> {
    let mut write_and_read_back = |target, value: [u8; 7]| {
        let mut payload = [target, slot, 0, 0, 0, 0, 0, 0, 0, 0];
        payload[3..].copy_from_slice(&value);
        send([8, 4, target, slot], &payload)?;
        binding(send, slot)
    };
    let mut current = old;
    if current.stored != new.stored {
        current = write_and_read_back(STORED, new.stored)?;
        if current.stored != new.stored {
            return Err("Stored mapping verification failed".into());
        }
    }
    if current.live != new.live {
        current = write_and_read_back(LIVE, new.live)?;
    }
    if current != new {
        return Err("Button verification failed".into());
    }
    Ok(())
}
fn read_light(send: &mut SendPacket, led: u8) -> Result<Light> {
    let effect = send([16, 131, 0, led], &[])?
        .try_into()
        .map_err(|_| "Unexpected RGB data")?;
    let [brightness] = send([16, 133, 1, led], &[])?
        .try_into()
        .map_err(|_| "Unexpected brightness")?;
    Ok(Light { effect, brightness })
}
fn read_sleep(send: &mut SendPacket) -> Result<u16> {
    let bytes = send([5, 0x84, 0, 0], &[])?
        .try_into()
        .map_err(|_| "Invalid sleep timer report")?;
    let seconds = u16::from_le_bytes(bytes);
    if !(60..=900).contains(&seconds) || !seconds.is_multiple_of(60) {
        return Err("Unsupported sleep timer".into());
    }
    Ok(seconds / 60)
}
fn process(
    job: Job,
    cache: Option<State>,
    partial: &mut Option<Light>,
    mut send: impl FnMut([u8; 4], &[u8]) -> Result<Vec<u8>>,
) -> Result<State> {
    let slot = job.slot;
    if !matches!(slot,3..=5|11|12|64..=75|80..=85) {
        return Err("Unsupported button".into());
    }
    let mut s = if let (Some(c), Some(_)) = (cache, job.edit) {
        c
    } else {
        let [raw] = send([5, 129, 0, 1], &[])?
            .try_into()
            .map_err(|_| "Invalid battery report")?;
        let battery = ((raw as u16 * 100 + 127) / 255) as u8;
        let table = Table::parse(&send([11, 132, 1, 0], &[])?).ok();
        let lights = [
            read_light(&mut send, 1)?,
            read_light(&mut send, 4)?,
            read_light(&mut send, 5)?,
        ];
        let top = [binding(&mut send, 11)?, binding(&mut send, 12)?];
        let binding = match slot {
            11 => top[0],
            12 => top[1],
            _ => binding(&mut send, slot)?,
        };
        State {
            address: 0,
            receiver: false,
            battery,
            sleep_minutes: read_sleep(&mut send).ok(),
            table,
            lights,
            top,
            binding,
        }
    };
    match job.edit {
        None => {}
        Some(Edit::Select) => {
            s.binding = binding(&mut send, slot)?;
        }
        Some(Edit::Sleep(old, new)) => {
            if !(1..=15).contains(&new) {
                return Err("Choose a sleep timer from 1 to 15 minutes.".into());
            }
            if s.sleep_minutes != Some(old) || read_sleep(&mut send)? != old {
                return Err("Sleep timer changed. Refresh first.".into());
            }
            if old != new {
                send([5, 4, 0, 0], &(new * 60).to_le_bytes())?;
                if read_sleep(&mut send)? != new {
                    return Err("Sleep timer verification failed. Refresh before retrying.".into());
                }
            }
            s.sleep_minutes = Some(new);
        }
        Some(Edit::Dpi(old, new)) => {
            let live = Table::parse(&send([11, 132, 1, 0], &[])?)?;
            if live != old {
                return Err("DPI changed. Refresh first.".into());
            }
            if new != old {
                send([11, 4, 1, 0], &new.0)?;
            }
            let t = Table::parse(&send([11, 132, 1, 0], &[])?)?;
            if t.count() != new.count()
                || t.active() != new.active()
                || (0..t.count()).any(|i| t.axes(i) != new.axes(i))
            {
                return Err("DPI verification failed".into());
            }
            s.table = Some(t);
        }
        Some(Edit::Rgb(i, old, new)) => {
            let led = ZONES[i];
            if !read_light(&mut send, led)?.equivalent(&old) {
                return Err("Lighting changed. Refresh first.".into());
            }
            let effect_changed = !old.equivalent(&Light {
                brightness: old.brightness,
                ..new
            });
            if effect_changed {
                send([16, 3, 0, led], &new.effect)?;
            }
            if old.brightness != new.brightness {
                send([16, 5, 1, led], &[new.brightness])?;
            }
            s.lights[i] = read_light(&mut send, led)?;
            if !s.lights[i].equivalent(&new) {
                return Err("RGB readback differs. Refresh to check.".into());
            }
            if effect_changed && matches!(new.effect[0], 0 | 3 | 4) {
                for (j, id) in ZONES.into_iter().enumerate() {
                    if j != i {
                        s.lights[j] = read_light(&mut send, id).inspect_err(|_| {
                            *partial = Some(s.lights[i]);
                        })?;
                    }
                }
            }
        }
        Some(Edit::Button(_, old, new)) => {
            if binding(&mut send, slot)? != old {
                return Err("Binding changed. Refresh first.".into());
            }
            write_button(&mut send, slot, old, new)?;
            s.binding = new;
        }
        Some(Edit::Pair(old, new)) => {
            if [binding(&mut send, 11)?, binding(&mut send, 12)?] != old {
                return Err("Top buttons changed. Refresh first.".into());
            }
            let new = new.map(Binding::both);
            for i in 0..2 {
                if let Err(e) = write_button(&mut send, 11 + i as u8, old[i], new[i]) {
                    return Err(format!("Preset incomplete. Write outcome unknown. Check both buttons after refresh. {e}").into());
                }
            }
            s.top = new;
            if matches!(slot, 11 | 12) {
                s.binding = new[(slot - 11) as usize];
            }
        }
    }
    if matches!(slot, 11 | 12) {
        s.top[(slot - 11) as usize] = s.binding
    }
    Ok(s)
}

// OpenSnek BLE_PROTOCOL.md, Naga V3 Pro 068E:00E9. The 36-byte read omits
// the final marker and padding. Preserve all reported bytes outside edits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Table([u8; 38]);
impl Table {
    pub(crate) fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 2 || !(1..=5).contains(&data[1]) {
            return Err("Invalid DPI count".into());
        }
        let count = data[1] as usize;
        let needed = 2 + 7 * count;
        if data.len() > 37 || data.len() + 1 < needed {
            return Err("Truncated DPI table".into());
        }
        let mut raw = [0; 38];
        raw[..data.len()].copy_from_slice(data);
        let table = Table(raw);
        let mut ids = Vec::new();
        for i in 0..count {
            let id = raw[2 + 7 * i];
            if ids.contains(&id) || table.axes(i).iter().any(|v| !(1..=50000).contains(v)) {
                return Err("Invalid DPI stage".into());
            }
            ids.push(id);
        }
        if !ids.contains(&raw[0]) {
            return Err("Unknown active stage".into());
        }
        Ok(table)
    }
    pub fn count(&self) -> usize {
        self.0[1] as usize
    }
    pub fn axes(&self, i: usize) -> [u16; 2] {
        [3 + 7 * i, 5 + 7 * i].map(|p| u16::from_le_bytes([self.0[p], self.0[p + 1]]))
    }
    pub fn active(&self) -> usize {
        (0..self.count())
            .find(|i| self.0[2 + 7 * i] == self.0[0])
            .unwrap()
    }
    #[cfg(test)]
    pub fn values(&self) -> [u16; 5] {
        std::array::from_fn(|i| u16::from_le_bytes([self.0[3 + 7 * i], self.0[4 + 7 * i]]))
    }
    pub fn set(&mut self, i: usize, axes: [u16; 2]) -> Result<()> {
        if i >= self.count() {
            return Err("Invalid DPI stage".into());
        }
        for (axis, dpi) in axes.into_iter().enumerate() {
            if dpi == self.axes(i)[axis] {
                continue;
            }
            if !(100..=50000).contains(&dpi) {
                return Err("Enter 100 to 50000 DPI".into());
            }
            let p = 3 + 7 * i + 2 * axis;
            self.0[p..p + 2].copy_from_slice(&dpi.to_le_bytes());
        }
        Ok(())
    }
    pub fn activate(&mut self, i: usize) {
        self.0[0] = self.0[2 + 7 * i]
    }
    #[cfg(test)]
    fn change(mut self, i: usize, v: u16) -> Result<Self> {
        self.set(i, [v, v])?;
        self.activate(i);
        Ok(self)
    }
}
mod receiver;
#[derive(Default)]
pub struct Connection {
    bluetooth: Option<Session>,
    receiver: Option<receiver::Receiver>,
}
impl Connection {
    pub fn run(
        &mut self,
        job: Job,
        trace: &mut Vec<(String, f64)>,
        partial: &mut Option<Light>,
    ) -> Result<State> {
        if job.edit.is_some() {
            if let Some(link) = self.receiver.as_mut() {
                let result = link.run(job, trace, partial);
                if result.is_err() {
                    self.receiver = None;
                }
                return result;
            }
            return Session::run(&mut self.bluetooth, job, trace, partial);
        }
        self.receiver = None;
        let failure = match receiver::Receiver::open() {
            Ok(Some(mut link)) => match link.run(job, trace, partial) {
                Ok(s) => {
                    self.receiver = Some(link);
                    self.bluetooth = None;
                    return Ok(s);
                }
                Err(e) => Some(e),
            },
            Ok(None) => None,
            Err(e) => Some(e),
        };
        Session::run(&mut self.bluetooth, job, trace, partial).map_err(|e| match failure {
            Some(err) => format!("2.4 GHz: {err} Bluetooth: {e}").into(),
            None => e,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) const REPORT: [u8; 36] = [
        1, 5, 1, 144, 1, 144, 1, 144, 1, 2, 32, 3, 32, 3, 32, 3, 3, 64, 6, 64, 6, 64, 6, 4, 128,
        12, 128, 12, 128, 12, 5, 0, 25, 0, 25, 0,
    ];
    #[test]
    fn device_report() {
        let t = Table::parse(&REPORT).unwrap();
        assert_eq!(t.values(), [400, 800, 1600, 3200, 6400]);
        assert_eq!(t.active(), 0);
        let edited = t.change(4, 50000).unwrap();
        assert_eq!(edited.active(), 4);
        assert_eq!(edited.values(), [400, 800, 1600, 3200, 50000]);
        assert_eq!(&edited.0[1..31], &REPORT[1..31]);
        assert_eq!(&edited.0[31..], &[80, 195, 80, 195, 0, 0, 0]);
        assert_eq!(t.change(1, 800).unwrap().change(0, 400).unwrap(), t);
        assert!(t.change(0, 50001).is_err());
    }
    #[test]
    fn reject_bad_report() {
        for n in 0..36 {
            assert!(Table::parse(&REPORT[..n]).is_err())
        }
        for i in [0, 1, 9] {
            let mut data = REPORT;
            data[i] = if i == 1 { 6 } else { data[2] };
            if i == 0 {
                data[i] = 9
            }
            assert!(Table::parse(&data).is_err())
        }
    }
}
#[cfg(test)]
mod integration {
    use super::*;
    fn emulate(edit: Option<Edit>, ignore: bool) -> Result<State> {
        let mut lights = [Light {
            effect: [3, 1, 40, 1, 0, 255, 0, 0, 255, 0],
            brightness: 85,
        }; 3];
        let mut block = [[6, 1, 1, 0, 0, 0, 0]; 2];
        let mut dpi = tests::REPORT;
        let mut sleep = vec![0x2c, 1];
        let mut state = process(Job { slot: 11, edit }, None, &mut None, |key, body| {
            let zone = ZONES.iter().position(|&led| led == key[3]);
            Ok(match key {
                [5, 129, 0, 1] => vec![155],
                [5, 0x84, 0, 0] => sleep.clone(),
                [5, 4, 0, 0] => {
                    assert_eq!(body, [0x84, 0x03]);
                    if !ignore {
                        sleep = body.to_vec();
                    }
                    vec![]
                }
                [8, 132, 0 | 1, 12] => vec![12, 0, 6, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                [11, 132, 1, 0] => dpi.to_vec(),
                [11, 4, 1, 0] => {
                    assert_eq!(body.len(), 38);
                    if !ignore {
                        dpi.copy_from_slice(&body[..36])
                    }
                    vec![]
                }
                [16, 131, 0, _] => lights[zone.unwrap()].effect.to_vec(),
                [16, 133, 1, _] => vec![lights[zone.unwrap()].brightness],
                [16, 3, 0, 4] => {
                    if !ignore {
                        lights[1].effect = body.try_into().unwrap();
                    }
                    vec![]
                }
                [16, 5, 1, 4] => {
                    lights[1].brightness = body[0];
                    vec![]
                }
                [8, 132, target, 11] => {
                    let mut d = vec![0; 16];
                    d[0] = 11;
                    for i in 0..7 {
                        d[2 * i + 2] = block[target as usize][i];
                        d[2 * i + 3] = 99;
                    }
                    d
                }
                [8, 4, target, 11] => {
                    assert_eq!(&body[..3], &[target, 11, 0]);
                    if !ignore {
                        block[target as usize].copy_from_slice(&body[3..])
                    }
                    vec![]
                }
                _ => panic!("Unexpected command {key:?}"),
            })
        })?;
        state.receiver = true;
        Ok(state)
    }
    #[test]
    fn sleep_timer_checks_live_value_and_verifies_seconds() {
        let state = emulate(None, false).unwrap();
        assert_eq!(state.sleep_minutes, Some(5));
        let edit = Some(Edit::Sleep(5, 15));
        assert_eq!(emulate(edit, false).unwrap().sleep_minutes, Some(15));
        assert!(emulate(edit, true).is_err());
        for minutes in [0, 15, 16] {
            let job = Job {
                slot: 11,
                edit: Some(Edit::Sleep(5, minutes)),
            };
            assert!(
                process(job, Some(state), &mut None, |key, body| {
                    assert_eq!(key, [5, 0x84, 0, 0]);
                    assert!(body.is_empty());
                    Ok(60u16.to_le_bytes().to_vec())
                })
                .is_err()
            );
        }
    }
    #[test]
    fn dpi_roundtrip() {
        let old = emulate(None, false).unwrap().table.unwrap();
        let edit = Some(Edit::Dpi(old, old.change(2, 1450).unwrap()));
        let t = emulate(edit, false).unwrap().table.unwrap();
        assert_eq!(t.values(), [400, 800, 1450, 3200, 6400]);
        assert_eq!(t.active(), 2);
        assert!(emulate(edit, true).is_err());
    }
    #[test]
    fn remap_and_lighting() {
        let s = emulate(None, false).unwrap();
        for (_, target) in crate::ACTIONS {
            let target = Binding::both(target);
            assert_eq!(
                emulate(Some(Edit::Button(0, s.binding, target)), false)
                    .unwrap()
                    .binding,
                target
            );
        }
        let new = Binding::both([2, 2, 1, 4, 0, 0, 0]);
        let edit = Some(Edit::Button(0, s.binding, new));
        assert_eq!(emulate(edit, false).unwrap().binding, new);
        assert!(emulate(edit, true).is_err());
        assert!(emulate(Some(Edit::Button(0, new, s.binding)), false).is_err());
        let rgb = Light {
            effect: [1, 0, 0, 1, 10, 20, 30, 0, 0, 0],
            brightness: 150,
        };
        let edit = Some(Edit::Rgb(1, s.lights[1], rgb));
        assert_eq!(
            emulate(edit, false).unwrap().lights,
            [s.lights[0], rgb, s.lights[2]]
        );
        assert!(emulate(edit, true).is_err());
    }
    #[test]
    fn select_only_reads_requested_slot() {
        let mut commands = vec![];
        let s = emulate(None, false).unwrap();
        let changed = process(
            Job {
                slot: 12,
                edit: Some(Edit::Select),
            },
            Some(s),
            &mut None,
            |k, _| {
                commands.push(k);
                Ok(vec![12, 0, 6, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0])
            },
        )
        .unwrap();
        assert_eq!(commands, [[8, 132, 0, 12], [8, 132, 1, 12]]);
        assert_eq!(changed.binding, Binding::both(crate::ORIGINAL[1]));
    }
    #[test]
    fn preset_and_restore() {
        let mut s = emulate(None, false).unwrap();
        let mut top = [crate::ORIGINAL; 2];
        for target in [crate::NAV, crate::ORIGINAL] {
            let job = Job {
                slot: 11,
                edit: Some(Edit::Pair(s.top, target)),
            };
            s = process(job, Some(s), &mut None, |key, payload| {
                let id = (key[3] - 11) as usize;
                let top = &mut top[key[2] as usize];
                if key[1] == 4 {
                    assert_eq!(&payload[..3], &[key[2], key[3], 0]);
                    top[id].copy_from_slice(&payload[3..]);
                    return Ok(vec![]);
                }
                let mut v = vec![0; 16];
                v[0] = key[3];
                for (i, b) in top[id].iter().enumerate() {
                    v[2 + 2 * i] = *b
                }
                Ok(v)
            })
            .unwrap();
            assert_eq!(top, [target; 2]);
            assert_eq!(s.binding, Binding::both(target[0]));
        }
    }
    #[test]
    fn stored_write_can_change_live_and_undo_restores_both() {
        let old = Binding {
            live: crate::NAV[0],
            stored: crate::ORIGINAL[0],
        };
        let next = Binding::both(crate::NAV[0]);
        let mut blocks = [old.live, old.stored];
        let mut writes = Vec::new();
        for (from, to) in [(old, next), (next, old)] {
            write_button(
                &mut |key, body| {
                    let target = key[2] as usize;
                    if key[1] == 4 {
                        writes.push(target);
                        blocks[target].copy_from_slice(&body[3..]);
                        blocks[0] = blocks[target];
                        return Ok(vec![]);
                    }
                    let mut data = vec![0; 16];
                    data[0] = 11;
                    for (i, b) in blocks[target].iter().enumerate() {
                        data[2 + i * 2] = *b;
                    }
                    Ok(data)
                },
                11,
                from,
                to,
            )
            .unwrap();
            assert_eq!(blocks, [to.live, to.stored]);
        }
        assert_eq!(writes, [1, 1, 0]);
    }
    #[test]
    fn stale_stored_mapping_stops_before_writes() {
        let s = emulate(None, false).unwrap();
        let old = Binding {
            stored: crate::NAV[0],
            ..s.binding
        };
        let err = process(
            Job {
                slot: 11,
                edit: Some(Edit::Button(0, old, Binding::both(crate::NAV[1]))),
            },
            Some(s),
            &mut None,
            |key, body| {
                assert_eq!(key[1], 132);
                assert!(body.is_empty());
                let mut data = vec![0; 16];
                data[0] = 11;
                for (i, byte) in s.binding.live.iter().enumerate() {
                    data[2 + i * 2] = *byte;
                }
                Ok(data)
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("Binding changed"));
    }
    #[test]
    fn short_tables_and_split_axes() {
        for n in 1..=5 {
            let mut data = tests::REPORT;
            data[1] = n as u8;
            data[5] = 145;
            let t = Table::parse(&data[..1 + 7 * n]).unwrap();
            assert_eq!(t.count(), n);
            assert_eq!(t.axes(0), [400, 401]);
            let mut full = Table::parse(&data).unwrap();
            full.set(0, [1000, 1500]).unwrap();
            assert_eq!(&full.0[9..36], &data[9..]);
        }
    }
    #[test]
    fn padded_and_split_notifications() {
        for size in [8, 20] {
            let (tx, rx) = mpsc::channel();
            let mut h = vec![0; size];
            h[0] = 44;
            h[1] = 23;
            h[7] = 2;
            tx.send(h).unwrap();
            tx.send(vec![3; 20]).unwrap();
            tx.send(vec![5; 20]).unwrap();
            let out = receive(&rx, 44, Instant::now() + Duration::from_secs(1)).unwrap();
            assert_eq!(out.len(), 23);
            assert_eq!(&out[20..], &[5; 3]);
        }
    }
    #[test]
    fn rgb_mode_specific_verification() {
        let mut a = emulate(None, false).unwrap().lights[0];
        let mut b = a;
        b.effect[6] = 77;
        assert!(a.equivalent(&b));
        a.effect[0] = 1;
        b.effect[0] = 1;
        assert!(!a.equivalent(&b));
        b = a;
        b.brightness = 0;
        assert!(!a.equivalent(&b));
    }
    #[test]
    fn worker_disconnect_recovers() {
        let mut app = crate::App::default();
        let (tx, rx) = mpsc::channel();
        drop(tx);
        app.pending = Some((
            Job {
                slot: 11,
                edit: None,
            },
            rx,
        ));
        let ctx = eframe::egui::Context::default();
        crate::style(&ctx);
        let frame = ctx.run(Default::default(), |ctx| app.draw(ctx));
        assert!(frame.shapes.iter().any(|item|matches!(&item.shape,eframe::egui::Shape::Text(t) if t.galley.text().contains("Device worker stopped"))));
        assert!(app.pending.is_none() && app.worker.is_none());
    }
    #[test]
    fn recovery_keeps_edits_only_against_the_original_mouse_settings() {
        let mut app = crate::App::default();
        let mut s = emulate(None, false).unwrap();
        let report = |state, edit| crate::Report {
            job: Job { slot: 11, edit },
            state,
            partial: None,
            steps: vec![],
            ms: 0.,
        };
        app.accept(report(Ok(s), None));
        app.sleep_draft = Some(15);
        app.sleep_original = Some(5);
        assert!(app.dirty(s));
        app.dpi[0][0] = "1300".into();
        app.drafts[0].brightness ^= 1;
        let draft = app.drafts[0];
        app.accept(report(Err("offline".into()), Some(Edit::Select)));
        s.address = 1;
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_err());
        s.address = 0;
        s.sleep_minutes = Some(10);
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_err());
        s.sleep_minutes = None;
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_ok());
        assert_eq!(app.sleep_draft, Some(15));
        s.sleep_minutes = Some(10);
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_err());
        s.sleep_minutes = Some(5);
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_ok());
        assert_eq!(app.sleep_draft, Some(15));
        s.lights[0].brightness ^= 2;
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_err());
        s.lights[0].brightness ^= 2;
        s.lights[1].brightness ^= 1;
        app.accept(report(Ok(s), None));
        assert!(app.last.as_ref().unwrap().state.is_ok());
        assert_eq!(app.sleep_draft, Some(15));
        s.sleep_minutes = Some(15);
        app.accept(report(Ok(s), Some(Edit::Sleep(5, 15))));
        assert_eq!(app.sleep_draft, None);
        assert_eq!(app.dpi[0][0], "1300");
        assert_eq!(app.drafts[0], draft);
        assert_eq!(app.drafts[1], s.lights[1]);
    }
    #[test]
    fn failed_sibling_read_retains_only_verified_lighting() {
        let s = emulate(None, false).unwrap();
        let old = s.lights[0];
        let wave = Light::from_preset(&[4, old.brightness, 0, 0, 0]).unwrap();
        let job = Job {
            slot: 11,
            edit: Some(Edit::Rgb(0, old, wave)),
        };
        for apply in [false, true] {
            let mut live = old;
            let mut partial = None;
            let result = process(job, Some(s), &mut partial, |key, _| {
                Ok(match key {
                    [16, 131, 0, 1] => live.effect.to_vec(),
                    [16, 133, 1, 1] => vec![live.brightness],
                    [16, 3, 0, 1] => {
                        if apply {
                            live = wave;
                        }
                        vec![]
                    }
                    [16, 131, 0, 4] => return Err("disconnected".into()),
                    _ => panic!("Unexpected command {key:?}"),
                })
            });
            assert!(result.is_err());
            assert_eq!(partial, apply.then_some(wave));
        }
    }
    #[test]
    fn indirect_zone_change_preserves_explicit_pending_preset() {
        let mut app = crate::App::default();
        let mut s = emulate(None, false).unwrap();
        let old = s.lights[0];
        app.baseline = Some(s);
        app.unsaved.insert((s.address, 1), old);
        s.lights[0].effect[0] = 2;
        s.lights[1].effect[0] = 4;
        app.accept(crate::Report {
            job: Job {
                slot: 11,
                edit: Some(Edit::Rgb(0, old, s.lights[0])),
            },
            state: Ok(s),
            partial: None,
            steps: vec![],
            ms: 0.,
        });
        assert_eq!(app.unsaved.get(&(s.address, 1)), Some(&old));
    }
    #[test]
    fn unsupported_effect_supersedes_only_its_own_pending_save() {
        let mut app = crate::App::default();
        let mut light = emulate(None, false).unwrap().lights[0];
        for key in [(1, 0), (2, 0), (1, 1)] {
            app.unsaved.insert(key, light);
        }
        light.effect[0] = 2;
        app.save_verified(1, 0, light);
        assert_eq!(
            app.unsaved.keys().copied().collect::<Vec<_>>(),
            [(1, 1), (2, 0)]
        );
        assert!(app.message.contains("cannot be saved"));
    }
    #[test]
    #[cfg(windows)]
    fn deadline_bounds_winrt_and_queued_notifications() {
        use windows_future::IAsyncOperation;
        let (release, blocked) = mpsc::channel();
        let op = IAsyncOperation::<u32>::spawn(move || {
            let _ = blocked.recv_timeout(Duration::from_secs(5));
            Ok(42)
        });
        let end = Instant::now() + Duration::from_millis(50);
        assert!(wait_for(end, || Ok(op)).is_err());
        let _ = release.send(());
        assert!(wait_for::<u32>(end, || panic!("started after deadline")).is_err());
        let (tx, rx) = mpsc::channel();
        tx.send(vec![1, 0, 0, 0, 0, 0, 0, 2]).unwrap();
        assert!(receive(&rx, 1, end).is_err());
        assert_eq!(
            wait_for(Instant::now() + Duration::from_secs(1), || Ok(
                IAsyncOperation::ready(Ok(42u32))
            ))
            .unwrap(),
            42
        );
    }

    #[test]
    fn wave_presets_keep_verified_parameters_and_load_legacy_files() {
        let mut wave = Light::from_preset(&[4, 77, 0, 0, 0]).unwrap();
        assert_eq!(&wave.effect[..3], &[4, 1, 40]);
        wave.effect[1..3].copy_from_slice(&[2, 60]);
        assert_eq!(Light::from_preset(&wave.preset()), Some(wave));
        assert!(Light::from_preset(&[2, 4, 77, 0, 0, 0, 2, 60]).is_none());
        assert!(Light::from_preset(&[1, 4, 77, 0, 0, 0, 3, 60]).is_none());
    }

    #[test]
    fn undo_follows_the_mouse_and_only_changed_slots_lose_it() {
        use eframe::egui::*;
        let mut app = crate::App {
            tab: 2,
            slot: 64,
            ..Default::default()
        };
        let ctx = Context::default();
        crate::style(&ctx);
        let mut s = emulate(None, false).unwrap();
        let report = |state, slot, edit| crate::Report {
            job: Job { slot, edit },
            state: Ok(state),
            partial: None,
            steps: vec![],
            ms: 0.,
        };
        let visible = |app: &mut crate::App| {
            ctx.run(Default::default(), |ctx| app.draw(ctx))
            .shapes.iter().any(|item| matches!(&item.shape,Shape::Text(t) if t.galley.text()=="Undo last change"))
        };
        let old = s.binding;
        s.binding = Binding::both(crate::NAV[0]);
        app.accept(report(s, 64, Some(Edit::Button(s.address, old, s.binding))));
        let before = s.top;
        s.top = crate::NAV.map(Binding::both);
        app.accept(report(s, 64, Some(Edit::Pair(before, crate::NAV))));
        assert!(visible(&mut app));
        app.mapping = 0;
        assert!(!visible(&mut app));
        assert!(app.mapping_dirty);
        app.reset_mapping(s.binding.live);
        assert!(visible(&mut app));
        s.address = 1;
        app.accept(report(s, 64, None));
        assert!(!visible(&mut app));
        s.address = 0;
        app.accept(report(s, 64, None));
        assert!(visible(&mut app));
        app.slot = 11;
        app.accept(report(s, 11, Some(Edit::Button(s.address, old, s.binding))));
        let before = s.top;
        s.top[1] = Binding::both(crate::ORIGINAL[1]);
        app.accept(report(s, 11, Some(Edit::Pair(before, crate::ORIGINAL))));
        assert!(visible(&mut app));
        s.top[0] = old;
        app.accept(report(s, 11, Some(Edit::Pair(before, crate::ORIGINAL))));
        assert!(app.undo.is_none());
    }
    #[test]
    fn reverting_mapping_unblocks_selection_without_bluetooth() {
        let mut app = crate::App {
            tab: 2,
            ..Default::default()
        };
        let mut s = emulate(None, false).unwrap();
        s.binding = Binding::both([2, 1, 1, 4, 0, 0, 0]);
        app.accept(crate::Report {
            job: Job {
                slot: 11,
                edit: None,
            },
            state: Ok(s),
            partial: None,
            steps: vec![],
            ms: 0.,
        });
        let ctx = eframe::egui::Context::default();
        crate::style(&ctx);
        for changed in [true, false] {
            app.mods[1] = changed;
            let _ = ctx.run(Default::default(), |ctx| app.draw(ctx));
            assert_eq!(app.dirty(s), changed);
            assert!(app.worker.is_none());
        }
    }
    #[test]
    fn custom_binding_and_drafts() {
        let mut s = emulate(None, false).unwrap();
        s.binding.live = [0x12, 1, 1, 0, 0, 0, 0];
        let mut app = crate::App::default();
        let report = |edit| crate::Report {
            job: Job { slot: 11, edit },
            state: Ok(s),
            partial: None,
            steps: vec![],
            ms: 0.,
        };
        app.accept(report(None));
        assert!(app.mapping > crate::ACTIONS.len() && !app.dirty(s));
        app.zone = 2;
        app.drafts[0].effect[9] ^= 1;
        assert!(!app.dirty(s));
        assert!(crate::describe([2, 2, 8, 4, 0, 0, 0]).starts_with("Custom"));
        app.drafts[1].brightness = 43;
        app.dpi[0][0] = "1234".into();
        app.accept(report(Some(Edit::Select)));
        assert_eq!(app.drafts[1].brightness, 43);
        assert_eq!(app.dpi[0][0], "1234");
        assert!(app.dirty(s));
        app.sleep_draft = Some(15);
        assert!(app.dirty(s));
    }
    #[test]
    fn controls_only_queue_explicit_apply() {
        use eframe::egui::*;
        let ctx = Context::default();
        crate::style(&ctx);
        let (tx, jobs) = mpsc::channel();
        let mut app = crate::App {
            worker: Some(tx),
            tab: 1,
            ..Default::default()
        };
        let state = emulate(None, false).unwrap();
        app.accept(crate::Report {
            job: Job {
                slot: 11,
                edit: None,
            },
            state: Ok(state),
            partial: None,
            steps: vec![],
            ms: 0.,
        });
        let click = |app: &mut crate::App, x, y| {
            let pos = pos2(x, y);
            for events in [
                vec![Event::PointerMoved(pos)],
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                }],
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            ] {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 630.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.draw(ctx),
                );
            }
        };
        for (x, y, zone) in [(121., 282., 2), (165., 334., 1), (165., 225., 0)] {
            click(&mut app, x, y);
            assert_eq!(app.zone, zone);
            assert!(!app.side_view && !app.dirty(state));
        }
        click(&mut app, 700., 360.);
        assert_ne!(app.drafts[0].brightness, state.lights[0].brightness);
        app.tab = 0;
        click(&mut app, 417., 496.);
        assert!(app.pending.is_none());
        click(&mut app, 750., 239.);
        let [x, y] = app.dpi_axes(0);
        assert_eq!(x, y);
        assert_ne!(x, 400);
        app.advanced_dpi = true;
        app.linked[0] = false;
        click(&mut app, 727., 239.);
        let axes = app.dpi_axes(0);
        assert_eq!(axes[0], x);
        assert_ne!(axes[1], y);
        assert!(jobs.try_recv().is_err());
        click(&mut app, 417., 496.);
        let (job, _, _) = jobs.try_recv().unwrap();
        assert!(matches!(job.edit,Some(Edit::Dpi(_,next)) if next.axes(0)==axes));

        app.pending = None;
        app.tab = 4;
        click(&mut app, 790., 298.);
        assert_eq!(app.sleep_draft, Some(15));
        assert!(jobs.try_recv().is_err());
        click(&mut app, 417., 496.);
        let (job, _, _) = jobs.try_recv().unwrap();
        assert!(matches!(job.edit, Some(Edit::Sleep(5, 15))));
    }
    #[test]
    fn close_guards_lighting_and_pending_save_keeps_load_available() {
        use eframe::egui::*;
        let ctx = Context::default();
        crate::style(&ctx);
        let (tx, jobs) = mpsc::channel();
        let mut app = crate::App {
            worker: Some(tx),
            tab: 1,
            ..Default::default()
        };
        let s = emulate(None, false).unwrap();
        app.accept(crate::Report {
            job: Job {
                slot: 11,
                edit: None,
            },
            state: Ok(s),
            partial: None,
            steps: vec![],
            ms: 0.,
        });
        let light = s.lights[0];
        app.unsaved.insert((s.address, 0), light);
        let frame = ctx.run(Default::default(), |ctx| app.draw(ctx));
        for label in ["Load saved", "Retry save"] {
            assert!(
                frame
                    .shapes
                    .iter()
                    .any(|item| matches!(&item.shape,Shape::Text(t) if t.galley.text()==label)),
                "{label}"
            );
        }
        app.unsaved.clear();
        app.request(&ctx, Some(Edit::Rgb(0, light, light)));
        let (_, reply, _) = jobs.try_recv().unwrap();
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let frame = ctx.run(input, |ctx| app.draw(ctx));
        assert!(
            frame.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::CancelClose)
        );
        drop(reply);
        let frame = ctx.run(Default::default(), |ctx| app.draw(ctx));
        assert!(
            !frame.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        );
    }
    #[test]
    fn headless_tabs() {
        use crate::{App, Report, style};
        use eframe::egui::*;
        let ctx = Context::default();
        style(&ctx);
        let mut app = App::default();
        app.accept(Report {
            job: Job {
                slot: 11,
                edit: None,
            },
            state: Ok(emulate(None, false).unwrap()),
            partial: None,
            steps: [
                "Connect",
                "Battery",
                "DPI stages",
                "Wheel effect",
                "Wheel level",
                "Logo effect",
                "Logo level",
                "Panel effect",
                "Panel level",
                "Button 11",
                "Button 12",
            ]
            .into_iter()
            .zip([94., 21., 61., 32., 33., 38., 31., 36., 45., 35., 33.])
            .map(|(k, t)| (k.into(), t))
            .collect(),
            ms: 459.,
        });
        for tab in 0..crate::TABS.len() {
            app.tab = tab;
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 630.));
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            let mut labels = 0;
            let mut dpi_fields = 0;
            for item in frame.shapes {
                if let Shape::Text(t) = item.shape {
                    let bounds = t.visual_bounding_rect();
                    if !item.clip_rect.intersects(bounds) {
                        continue;
                    }
                    if tab == 0 {
                        assert!(!matches!(t.galley.text(), "X" | "Y" | "Link"));
                        dpi_fields += usize::from(t.galley.text() == "DPI");
                    }
                    labels += 1;
                    assert!(
                        rect.expand(1.).contains_rect(bounds),
                        "tab {tab}: {} {bounds:?}",
                        t.galley.text()
                    );
                }
            }
            if tab == 0 {
                assert_eq!(dpi_fields, 5);
            }
            assert!(labels > 10);
        }
        for (size, zoom) in [
            (vec2(2560., 1370.), 1.),
            (vec2(2560., 1370.), 1.25),
            (vec2(900., 630.), 1.25),
        ] {
            ctx.set_zoom_factor(zoom);
            for _ in 0..2 {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            size / ctx.zoom_factor(),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.draw(ctx),
                );
            }
            assert_eq!(ctx.zoom_factor(), zoom);
        }
    }
}
