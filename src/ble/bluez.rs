use super::*;
use dbus::{
    Path,
    arg::{PropMap, Variant, prop_cast},
    blocking::{
        Connection,
        stdintf::org_freedesktop_dbus::{ObjectManager, PropertiesPropertiesChanged},
    },
    message::MatchRule,
};
use std::collections::HashMap;

const BLUEZ: &str = "org.bluez";
const CHAR: &str = "org.bluez.GattCharacteristic1";
const SERVICE_UUID: &str = "52401523-f97c-7f90-0e7f-6c6f4e36db1c";
const TX_UUID: &str = "52401524-f97c-7f90-0e7f-6c6f4e36db1c";
const RX_UUID: &str = "52401525-f97c-7f90-0e7f-6c6f4e36db1c";

pub struct Session {
    conn: Connection,
    address: u64,
    tx: Path<'static>,
    rx: mpsc::Receiver<Vec<u8>>,
    cached: Option<State>,
}

fn string<'a>(props: &'a PropMap, field: &str) -> Option<&'a str> {
    props.get(field)?.0.as_str()
}

impl Session {
    fn connect(end: Instant) -> Result<Self> {
        let conn = Connection::new_system()?;
        let objects = conn
            .with_proxy(BLUEZ, "/", remaining(end)?)
            .get_managed_objects()?;
        let mut devices = objects.iter().filter_map(|(path, interfaces)| {
            let props = interfaces.get("org.bluez.Device1")?;
            let name = string(props, "Name")?;
            (matches!(name, "Naga V3 Pro" | "Razer Naga V3 Pro")
                && prop_cast::<bool>(props, "Paired") == Some(&true))
            .then_some((path, props))
        });
        let (path, props) = devices.next().ok_or("Pair Naga V3 Pro first")?;
        if devices.next().is_some() {
            return Err("Multiple paired Naga mice".into());
        }
        if ["Connected", "ServicesResolved"]
            .iter()
            .any(|k| prop_cast::<bool>(props, k) != Some(&true))
        {
            return Err("Mouse asleep or not connected. Wake it and refresh.".into());
        }
        let address = u64::from_str_radix(
            &string(props, "Address")
                .ok_or("Missing Bluetooth address")?
                .replace(':', ""),
            16,
        )?;
        let service = objects
            .iter()
            .find_map(|(p, interfaces)| {
                let props = interfaces.get("org.bluez.GattService1")?;
                (prop_cast::<Path>(props, "Device") == Some(path)
                    && string(props, "UUID") == Some(SERVICE_UUID))
                .then_some(p)
            })
            .ok_or("Missing Naga BLE service")?;
        let characteristic = |uuid: &str| {
            objects
                .iter()
                .find_map(|(p, interfaces)| {
                    let props = interfaces.get(CHAR)?;
                    (prop_cast::<Path>(props, "Service") == Some(service)
                        && string(props, "UUID") == Some(uuid))
                    .then(|| p.clone())
                })
                .ok_or("Missing Naga BLE characteristic")
        };
        let tx = characteristic(TX_UUID)?;
        let notify = characteristic(RX_UUID)?;
        let (sender, rx) = mpsc::channel();
        let rule = MatchRule::new_signal("org.freedesktop.DBus.Properties", "PropertiesChanged")
            .with_sender(BLUEZ)
            .with_path(notify.clone());
        conn.add_match(rule, move |signal: PropertiesPropertiesChanged, _, _| {
            if signal.interface_name == CHAR
                && let Some(value) = prop_cast::<Vec<u8>>(&signal.changed_properties, "Value")
            {
                let _ = sender.send(value.clone());
            }
            true
        })?;
        let (): () = conn
            .with_proxy(BLUEZ, notify, remaining(end)?)
            .method_call(CHAR, "StartNotify", ())?;
        Ok(Self {
            conn,
            address,
            tx,
            rx,
            cached: None,
        })
    }

    fn exchange(&self, end: Instant, key: [u8; 4], payload: &[u8]) -> Result<Vec<u8>> {
        let header = request_header(key, payload);
        let options = HashMap::from([("type", Variant("request"))]);
        for packet in std::iter::once(header.as_slice()).chain(payload.chunks(20)) {
            let (): () = self
                .conn
                .with_proxy(BLUEZ, &self.tx, remaining(end)?)
                .method_call(CHAR, "WriteValue", (packet, &options))?;
        }
        let deadline = end.min(Instant::now() + Duration::from_secs(3));
        receive_packets(header[0], || {
            loop {
                let left = remaining(deadline)?;
                if let Ok(value) = self.rx.try_recv() {
                    return Ok(value);
                }
                self.conn.process(left)?;
            }
        })
    }

    pub fn run(
        session: &mut Option<Self>,
        job: Job,
        trace: &mut Vec<(String, f64)>,
        partial: &mut Option<Light>,
    ) -> Result<State> {
        let end = Instant::now() + Duration::from_secs(15);
        if !matches!(job.edit, None | Some(Edit::Dpi(..) | Edit::Sleep(..))) {
            return Err("Only DPI and sleep timer edits are supported on Linux".into());
        }
        if job.edit.is_some() && session.is_none() {
            return Err("Refresh before changing settings.".into());
        }
        if session.is_none() {
            *session = Some(Self::connect(end)?);
        }
        let link = session.as_mut().unwrap();
        let mut send = |key, body: &[u8]| {
            let start = Instant::now();
            let result = link.exchange(end, key, body);
            let label = match key {
                [5, 129, ..] => "Battery",
                [5, 132, ..] => "Sleep timer",
                [5, 4, ..] => "Save sleep timer",
                [11, 132, ..] => "DPI stages",
                _ => "Save DPI",
            };
            trace.push((label.into(), start.elapsed().as_secs_f64() * 1000.));
            result
        };
        let result = (|| {
            if job.edit.is_some() {
                return process(
                    job,
                    Some(link.cached.ok_or("Refresh first")?),
                    partial,
                    send,
                );
            }
            let table = Table::parse(&send([11, 132, 1, 0], &[])?)?;
            let [raw]: [u8; 1] = send([5, 129, 0, 1], &[])?
                .try_into()
                .map_err(|_| "Invalid battery report")?;
            // Lighting and remapping are hidden on Linux. Never query or write them.
            let binding = Binding::both([0; 7]);
            Ok(State {
                address: link.address,
                receiver: false,
                battery: ((raw as u16 * 100 + 127) / 255) as u8,
                sleep_minutes: read_sleep(&mut send).ok(),
                table: Some(table),
                lights: [Light {
                    effect: [0; 10],
                    brightness: 0,
                }; 3],
                top: [binding; 2],
                binding,
            })
        })();
        match result {
            Ok(state) => link.cached = Some(state),
            Err(_) => *session = None,
        }
        result
    }
}
