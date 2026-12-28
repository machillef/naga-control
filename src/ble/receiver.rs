use super::*;
use hidapi::{HidApi, HidDevice};
use std::hash::{DefaultHasher, Hash, Hasher};

pub struct Receiver {
    device: HidDevice,
    cached: Option<State>,
}

fn checksum(p: &[u8]) -> u8 {
    p[3..89].iter().fold(0, |a, b| a ^ b)
}

// USB has a leading storage selector and big-endian X/Y pairs.
// Keep the trailing two bytes of each stage opaque across edits.
fn swap_axes(table: &mut [u8]) -> Result<()> {
    if table.len() != 37 || !(1..=5).contains(&table[1]) {
        return Err("Invalid receiver DPI table".into());
    }
    let count = table[1] as usize;
    for stage in table[2..].as_chunks_mut::<7>().0.iter_mut().take(count) {
        stage.swap(1, 2);
        stage.swap(3, 4);
    }
    Ok(())
}

impl Receiver {
    pub fn open() -> Result<Option<Self>> {
        let api = HidApi::new()?;
        let mut matches = api.device_list().filter(|d| {
            (d.vendor_id(), d.product_id(), d.interface_number()) == (0x1532, 0x00e8, 3)
        });
        let Some(info) = matches.next() else {
            return Ok(None);
        };
        if matches.any(|other| other.path() != info.path()) {
            return Err("Connect only one Naga receiver.".into());
        }
        let device = info
            .open_device(&api)
            .map_err(|e| format!("Cannot open Naga receiver. Check HID permissions. {e}"))?;
        Ok(Some(Self {
            device,
            cached: None,
        }))
    }

    fn report(&self, class: u8, id: u8, len: usize, args: &[u8]) -> Result<Vec<u8>> {
        let mut p = [0u8; 91];
        p[2] = 0x1f;
        p[6..9].copy_from_slice(&[len as u8, class, id]);
        p[9..9 + args.len()].copy_from_slice(args);
        p[89] = checksum(&p);
        self.device.send_feature_report(&p)?;
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(20));
            let mut r = [0u8; 91];
            if self.device.get_feature_report(&mut r)? != 91
                || r[2] != p[2]
                || r[6..9] != p[6..9]
                || checksum(&r) != r[89]
            {
                return Err("Invalid Naga receiver reply. Refresh first.".into());
            }
            match r[1] {
                1 => continue,
                2 => return Ok(r[9..9 + len].to_vec()),
                status => {
                    return Err(format!(
                        "Receiver {class:02X}/{id:02X} status {status}. Wake the mouse."
                    )
                    .into());
                }
            }
        }
        Err("Receiver busy. Refresh before retrying.".into())
    }

    pub fn run(
        &mut self,
        job: Job,
        trace: &mut Vec<(String, f64)>,
        partial: &mut Option<Light>,
    ) -> Result<State> {
        let serial = self.report(0, 130, 22, &[])?;
        if !serial[0].is_ascii_alphanumeric() {
            return Err("Receiver has no mouse".into());
        }
        let mut hash = DefaultHasher::new();
        serial.hash(&mut hash);
        let address = hash.finish() | (1 << 63);
        if job.edit.is_some() && self.cached.is_none_or(|s| s.address != address)
            || matches!(job.edit,Some(Edit::Button(expected,..)) if expected!=address)
        {
            return Err("Mouse changed. Refresh first.".into());
        }
        let mut s = process(job, self.cached, partial, |key, body| {
            let start = Instant::now();
            let result = exchange(|c, i, n, a| self.report(c, i, n, a), key, body);
            trace.push((
                format!("2.4 GHz {key:02X?}"),
                start.elapsed().as_secs_f64() * 1000.,
            ));
            result
        })?;
        s.address = address;
        s.receiver = true;
        self.cached = Some(s);
        Ok(s)
    }
}
fn exchange(
    mut report: impl FnMut(u8, u8, usize, &[u8]) -> Result<Vec<u8>>,
    key: [u8; 4],
    body: &[u8],
) -> Result<Vec<u8>> {
    match key {
        [5, 129, 0, 1] => Ok(vec![report(7, 128, 2, &[])?[1]]),
        [5, 132, 0, 0] => {
            let r = report(7, 0x83, 2, &[])?;
            Ok(vec![r[1], r[0]])
        }
        [5, 4, 0, 0] => {
            let seconds = body.try_into().map(u16::from_le_bytes)?;
            report(7, 0x03, 2, &seconds.to_be_bytes())?;
            Ok(vec![])
        }
        [11, 132, 1, 0] => {
            let mut t = report(4, 134, 38, &[1])?;
            if t.remove(0) != 1 {
                return Err("Wrong DPI layer".into());
            }
            swap_axes(&mut t)?;
            Ok(t)
        }
        [11, 4, 1, 0] => {
            let mut t = vec![1];
            t.extend_from_slice(&body[..37]);
            swap_axes(&mut t[1..])?;
            report(4, 6, 38, &t)?;
            let active = Table::parse(&body[..37])?;
            let [x, y] = active.axes(active.active()).map(u16::to_be_bytes);
            let live = report(4, 133, 7, &[0])?;
            if live[1..5] != [x[0], x[1], y[0], y[1]] {
                return Err("Active DPI differs. Refresh to check the saved stages.".into());
            }
            Ok(vec![])
        }
        [8, 132, target, slot] => {
            let prefix = [target, slot, 0];
            let b = report(2, 140, 10, &prefix)?;
            if !b.starts_with(&prefix) {
                return Err("Wrong receiver button".into());
            }
            let mut v = vec![slot, 0];
            for x in &b[3..] {
                v.extend([*x, 0]);
            }
            Ok(v)
        }
        [8, 4, ..] => report(2, 12, 10, body),
        [16, id, target, led] => {
            let (cmd, len) = match id {
                131 => (130, 12),
                133 => (132, 3),
                3 => (2, 12),
                5 => (4, 3),
                _ => return Err("Unknown LED command".into()),
            };
            let mut args = vec![target, led];
            args.extend_from_slice(body);
            let r = report(15, cmd, len, &args)?;
            if body.is_empty() && !r.starts_with(&args) {
                return Err("Wrong receiver LED".into());
            }
            Ok(r[2..].to_vec())
        }
        _ => Err("Unsupported receiver command".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_sleep_timer_big_endian() {
        let read = exchange(
            |c, i, n, a| {
                assert_eq!((c, i, n, a), (7, 0x83, 2, &[][..]));
                Ok(vec![0x01, 0x2c])
            },
            [5, 132, 0, 0],
            &[],
        )
        .unwrap();
        assert_eq!(read, [0x2c, 0x01]);
        exchange(
            |c, i, n, a| {
                assert_eq!((c, i, n, a), (7, 0x03, 2, &[0x03, 0x84][..]));
                Ok(vec![])
            },
            [5, 4, 0, 0],
            &900u16.to_le_bytes(),
        )
        .unwrap();
    }

    #[test]
    fn receiver_dpi_roundtrip() {
        let mut raw = vec![1, 1, 1, 1, 5, 20, 5, 20, 6, 64];
        raw.resize(38, 0);
        let data = exchange(
            |c, i, n, a| {
                assert_eq!((c, i, n, a), (4, 134, 38, &[1][..]));
                Ok(raw.clone())
            },
            [11, 132, 1, 0],
            &[],
        )
        .unwrap();
        let mut table = Table::parse(&data).unwrap();
        assert_eq!(table.axes(0), [1300, 1300]);
        table.set(0, [800, 1600]).unwrap();
        raw[4..8].copy_from_slice(&[3, 32, 6, 64]);
        let mut calls = vec![];
        exchange(
            |c, i, n, a| {
                calls.push((c, i, n));
                if i == 6 {
                    assert_eq!(a, raw);
                    return Ok(vec![]);
                }
                Ok(vec![0, 3, 32, 6, 64, 0, 0])
            },
            [11, 4, 1, 0],
            &table.0,
        )
        .unwrap();
        assert_eq!(calls, [(4, 6, 38), (4, 133, 7)]);
    }

    #[test]
    fn receiver_button_layers() {
        for (slot, action) in [(11, 5), (12, 4)] {
            let b = binding(
                &mut |key, body| {
                    exchange(
                        |c, i, n, a| {
                            assert_eq!((c, i, n), (2, 140, 10));
                            assert_eq!(a, [key[2], slot, 0]);
                            Ok(vec![a[0], slot, 0, 1, 1, action, 0, 0, 0, 0])
                        },
                        key,
                        body,
                    )
                },
                slot,
            )
            .unwrap();
            assert_eq!(b, Binding::both([1, 1, action, 0, 0, 0, 0]));
        }
        assert!(exchange(|_, _, _, _| Ok(vec![0; 10]), [8, 132, 1, 11], &[]).is_err());
    }

    #[test]
    fn receiver_button_writes_and_lighting() {
        for layer in [LIVE, STORED] {
            let payload = [layer, 11, 0, 1, 1, 5, 0, 0, 0, 0];
            exchange(
                |c, i, n, a| {
                    assert_eq!((c, i, n), (2, 12, 10));
                    assert_eq!(a, payload);
                    Ok(vec![])
                },
                [8, 4, layer, 11],
                &payload,
            )
            .unwrap();
        }
        let effect = [1, 0, 0, 1, 12, 34, 56, 0, 0, 0];
        let mut calls = vec![];
        let mut send = |key, body: &[u8]| {
            exchange(
                |c, i, n, a| {
                    assert_eq!(c, 15);
                    calls.push(i);
                    let mut reply = match i {
                        2 | 130 => vec![0, 4],
                        4 | 132 => vec![1, 4],
                        _ => panic!("Unexpected lighting command"),
                    };
                    if n == 12 {
                        reply.extend(effect)
                    } else {
                        reply.push(85)
                    }
                    assert_eq!(reply.len(), n);
                    assert_eq!(a, if i < 128 { &reply[..] } else { &reply[..2] });
                    Ok(reply)
                },
                key,
                body,
            )
        };
        send([16, 3, 0, 4], &effect).unwrap();
        send([16, 5, 1, 4], &[85]).unwrap();
        assert_eq!(
            read_light(&mut send, 4).unwrap(),
            Light {
                effect,
                brightness: 85
            }
        );
        assert_eq!(calls, [2, 4, 130, 132]);
        assert!(exchange(|_, _, _, _| Ok(vec![1, 5, 85]), [16, 133, 1, 4], &[]).is_err());
    }
}
