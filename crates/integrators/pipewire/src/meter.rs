//! Visible meter demand. Only reduced measurements leave the PipeWire loop.
use manifold_protocols::{LiveObject, NodeClass};
use manifold_vocab::{BindValue, IntegratorEvent, Lease, PendingValues, Unavailable};
use pipewire as pw;
use pw::spa::{
    param::{
        ParamType,
        audio::{AudioFormat, AudioInfoRaw},
    },
    pod::{Object, Pod, Value, serialize::PodSerializer},
    utils::{Direction, SpaTypes},
};
use std::{
    cell::RefCell,
    io::Cursor,
    rc::Rc,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default)]
struct Channel {
    energy: f64,
    peak: f32,
}
#[derive(Default)]
struct Window {
    channels: usize,
    count: u64,
    values: [Channel; 32],
}
impl Window {
    fn add(&mut self, bytes: &[u8], stride: i32) -> bool {
        let frame = self.channels * 4;
        if !(1..=32).contains(&self.channels)
            || stride < 0
            || (stride != 0 && stride as usize != frame)
            || !bytes.len().is_multiple_of(frame)
        {
            return false;
        }
        let mut next = self.values;
        for frame in bytes.chunks_exact(frame) {
            for (channel, sample) in next.iter_mut().zip(frame.as_chunks::<4>().0) {
                let value = f32::from_le_bytes(*sample);
                if !value.is_finite() {
                    return false;
                }
                channel.peak = channel.peak.max(value.abs());
                channel.energy += f64::from(value).powi(2);
            }
        }
        self.values = next;
        self.count += (bytes.len() / frame) as u64;
        true
    }
    fn finish(&mut self) -> Option<(f32, f32)> {
        let count = std::mem::take(&mut self.count);
        if count == 0 {
            return None;
        }
        let values = std::mem::take(&mut self.values);
        Some(
            values[..self.channels]
                .iter()
                .fold((0f32, 0f32), |(rms, peak), v| {
                    (
                        rms.max((v.energy / count as f64).sqrt() as f32),
                        peak.max(v.peak),
                    )
                }),
        )
    }
}

pub fn run(
    live: LiveObject,
    lease: Lease,
    stop: pw::channel::Receiver<()>,
    sender: Sender<IntegratorEvent>,
) {
    let batch = PendingValues::default();
    let send = move |field: &str, value| {
        batch.publish(
            &sender,
            BindValue {
                lease: lease.clone(),
                field: field.into(),
                value,
            },
        )
    };
    let unavailable = send.clone();
    if capture(live, stop, send).is_err() {
        for field in ["signal", "peak", "rms", "window", "history", "db"] {
            unavailable(field, Err(Unavailable::NotRunning));
        }
    }
}
fn capture(
    live: LiveObject,
    stop: pw::channel::Receiver<()>,
    send: impl Fn(&str, Result<String, Unavailable>) + 'static,
) -> Result<(), Unavailable> {
    let graph = crate::graph::observe(live.generation, false, None, None)?;
    let node = graph
        .nodes
        .iter()
        .find(|n| n.target.live == live && matches!(n.class, NodeClass::Output | NodeClass::Input))
        .ok_or(Unavailable::NotApplicable)?;
    let output = node.class == NodeClass::Output;
    let fail = |_| Unavailable::Failed;
    let main = pw::main_loop::MainLoopRc::new(None).map_err(fail)?;
    let quit = main.clone();
    let _stop = stop.attach(main.loop_(), move |_| quit.quit());
    let context = pw::context::ContextRc::new(
        &main,
        Some(pw::properties::properties! {
            "module.rt"=>"false","module.client-device"=>"false","module.session-manager"=>"false",
        }),
    )
    .map_err(fail)?;
    let core = context.connect_rc(None).map_err(fail)?;
    let props = pw::properties::properties! {
        "node.name"=>format!("manifold-meter-{}",live.serial),
        "target.object"=>live.serial.to_string(),
        "media.type"=>"Audio","media.category"=>"Capture","media.role"=>"Monitor",
        "node.passive"=>if output {"true"}else{"false"},
        "stream.capture.sink"=>if output {"true"}else{"false"},
        "node.dont-fallback"=>"true","node.dont-reconnect"=>"true",
        "state.restore-props"=>"false","state.restore-target"=>"false","state.default-volume"=>"1.0",
    };
    let stream = pw::stream::StreamBox::new(&core, "Manifold meter", props).map_err(fail)?;
    let window = Rc::new(RefCell::new(Window::default()));
    let _listener = stream
        .add_local_listener_with_user_data(window.clone())
        .param_changed(|_, state, id, param| {
            if id != ParamType::Format.as_raw() {
                return;
            }
            let mut info = AudioInfoRaw::new();
            *state.borrow_mut() = Window::default();
            if let Some(pod) = param
                && info.parse(pod).is_ok()
                && info.format() == AudioFormat::F32LE
                && (1..=32).contains(&info.channels())
            {
                state.borrow_mut().channels = info.channels() as usize;
            }
        })
        .process(|stream, state| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let chunk = data.chunk();
            let offset = chunk.offset() as usize;
            let size = chunk.size() as usize;
            let stride = chunk.stride();
            if let Some(bytes) = data
                .data()
                .and_then(|b| b.get(offset..offset.saturating_add(size)))
            {
                state.borrow_mut().add(bytes, stride);
            }
        })
        .register()
        .map_err(fail)?;
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    if !node.channels.is_empty() {
        if node.channels.len() > 32 {
            return Err(Unavailable::NotApplicable);
        }
        let mut map = info.position();
        for (slot, channel) in map.iter_mut().zip(&node.channels) {
            *slot = channel.position;
        }
        info.set_channels(node.channels.len() as u32);
        info.set_position(map);
    }
    let object = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    let bytes = PodSerializer::serialize(Cursor::new(vec![]), &Value::Object(object))
        .map_err(|_| Unavailable::Failed)?
        .0
        .into_inner();
    use pw::stream::StreamFlags as Flags;
    stream
        .connect(
            Direction::Input,
            None,
            Flags::AUTOCONNECT | Flags::MAP_BUFFERS | Flags::DONT_RECONNECT,
            &mut [Pod::from_bytes(&bytes).ok_or(Unavailable::Failed)?],
        )
        .map_err(fail)?;
    let last = std::cell::Cell::new(Instant::now());
    let stale = std::cell::Cell::new(false);
    // Three 40 ms windows per graph point. Hold the loudest transient
    // across the bucket. Only the reduced 24-point trace is retained.
    let history = RefCell::new(([0u16; 24], 0u8, 0f32));
    let timer = main.loop_().add_timer(move |_| {
        if let Some((rms, peak)) = window.borrow_mut().finish() {
            last.set(Instant::now());
            stale.set(false);
            let scale = |v: f32| ((1. + v.log10() / 3.).clamp(0., 1.) * 1000.).round() as u16;
            send(
                "window",
                Ok(format!(
                    "{} {} {}",
                    scale(rms),
                    scale(peak),
                    u8::from(peak >= 1.)
                )),
            );
            let mut graph = history.borrow_mut();
            let (points, count, high) = &mut *graph;
            *high = high.max(peak);
            *count += 1;
            if *count == 3 {
                points.rotate_left(1);
                points[23] = scale(*high);
                send(
                    "history",
                    Ok(points
                        .iter()
                        .map(u16::to_string)
                        .collect::<Vec<_>>()
                        .join(",")),
                );
                let label = if *high >= 1. {
                    "Clip".into()
                } else if *high < 0.001 {
                    "Quiet".into()
                } else {
                    format!("{:.0} dB", 20. * high.log10())
                };
                send("db", Ok(label));
                *high = 0.;
                *count = 0;
            }
            send("rms", Ok(scale(rms).to_string()));
            send("peak", Ok(scale(peak).to_string()));
            send(
                "signal",
                Ok(format!(
                    "RMS {:.3} · peak {:.3}{}",
                    rms,
                    peak,
                    if peak >= 1. { " · clipping" } else { "" }
                )),
            );
        } else if !stale.get() && last.get().elapsed() >= Duration::from_millis(300) {
            stale.set(true);
            *history.borrow_mut() = ([0; 24], 0, 0.);
            // Passive output taps stop receiving buffers when the sink sleeps.
            // Clear the graph without waking a suspended device.
            send("db", Ok("Idle".into()));
            send("history", Ok(["0"; 24].join(",")));
            for field in ["signal", "peak", "rms", "window"] {
                send(field, Err(Unavailable::NotRunning));
            }
        }
    });
    let interval = Some(Duration::from_millis(40));
    timer.update_timer(interval, interval);
    main.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_channels_weight_windows_and_distinguish_missing_from_silence() {
        let mut window = Window {
            channels: 2,
            ..Default::default()
        };
        assert_eq!(window.finish(), None);
        assert!(window.add(&[0; 8], 8));
        assert_eq!(window.finish(), Some((0., 0.)));
        let bytes = |samples: &[f32]| {
            samples
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>()
        };
        assert!(window.add(&bytes(&[0., -1.25]), 8));
        assert!(window.add(&[0; 24], 8));
        assert!(!window.add(&bytes(&[1., f32::NAN]), 8));
        assert!(!window.add(&[0; 7], 8));
        assert!(!window.add(&[0; 8], 4));
        assert_eq!(window.finish(), Some((0.625, 1.25)));
    }
}
