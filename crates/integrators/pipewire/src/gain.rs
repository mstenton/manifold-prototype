//! PipeWire exposes linear channel gains. Manifold displays cubic volume.
use manifold_protocols::{AudioCommand, FULL_LEVEL};
use pipewire::spa::{
    pod::{Property, PropertyFlags, Value, ValueArray},
    sys::{SPA_PROP_channelVolumes as CHANNELS, SPA_PROP_mute as MUTE, SPA_PROP_volume as VOLUME},
};

#[derive(Default)]
pub struct Controls {
    pub mute: Option<bool>,
    pub mute_writable: bool,
    pub writable: bool,
    pub level_writable: bool,
    positions: Vec<u32>,
    channels: Vec<f32>,
    scalar: Option<f32>,
}

const STEREO: [u32; 2] = [
    pipewire::spa::sys::SPA_AUDIO_CHANNEL_FL,
    pipewire::spa::sys::SPA_AUDIO_CHANNEL_FR,
];
impl Controls {
    pub fn stereo_levels(&self) -> Option<[u32; 2]> {
        if self.positions != STEREO || self.channels.len() != 2 {
            return None;
        }
        Some([0, 1].map(|i| (self.channels[i].cbrt() * FULL_LEVEL as f32).round() as u32))
    }

    fn stereo_change(&self, cmd: AudioCommand) -> Option<Property> {
        self.stereo_levels()?;
        let mut values = self.channels.clone();
        match cmd {
            AudioCommand::SetLeft(level) | AudioCommand::SetRight(level) if level <= FULL_LEVEL => {
                let side = usize::from(matches!(cmd, AudioCommand::SetRight(_)));
                values[side] = (level as f32 / FULL_LEVEL as f32).powi(3);
            }
            AudioCommand::StereoBalance(p) if p.unsigned_abs() <= FULL_LEVEL => {
                let peak = self.peak()?;
                if peak > 1.0 {
                    return None;
                }
                let offset = p as f32 / FULL_LEVEL as f32;
                values[0] = peak * (1. - offset.max(0.));
                values[1] = peak * (1. + offset.min(0.));
            }
            _ => return None,
        }
        Some(Property::new(
            CHANNELS,
            Value::ValueArray(ValueArray::Float(values)),
        ))
    }

    pub fn observe(&mut self, property: Property) {
        let write = !property.flags.contains(PropertyFlags::READONLY);
        match (property.key, property.value) {
            (pipewire::spa::sys::SPA_PROP_channelMap, Value::ValueArray(ValueArray::Id(map))) => {
                self.positions = map.iter().map(|v| v.0).collect();
            }
            (CHANNELS, Value::ValueArray(ValueArray::Float(channels)))
                if !channels.is_empty() && channels.iter().all(|v| v.is_finite() && *v >= 0.) =>
            {
                self.channels = channels;
                self.level_writable = write;
            }
            (VOLUME, Value::Float(gain))
                if self.channels.is_empty() && gain.is_finite() && gain >= 0. =>
            {
                self.scalar = Some(gain);
                self.level_writable = write;
            }
            (MUTE, Value::Bool(v)) => {
                self.mute = Some(v);
                self.mute_writable = write;
            }
            _ => {}
        }
    }

    pub fn layout(&self) -> Vec<manifold_protocols::AudioChannel> {
        if self.positions.len() != self.channels.len() {
            return vec![];
        }
        let max = self.peak().unwrap_or_default();
        self.positions
            .iter()
            .zip(&self.channels)
            .map(|(&position, &v)| manifold_protocols::AudioChannel {
                position,
                ratio: if max == 0. {
                    1_000_000
                } else {
                    (v / max * 1_000_000.).round() as u32
                },
            })
            .collect()
    }
    fn peak(&self) -> Option<f32> {
        self.channels
            .iter()
            .copied()
            .reduce(f32::max)
            .or(self.scalar)
    }

    pub fn linear_gain(&self) -> Option<u32> {
        self.peak().map(|v| (v * 1_000_000.).round() as u32)
    }
    pub fn balance(&self, base: &manifold_protocols::BalanceBase, gain: u32) -> Option<Property> {
        if !self.writable
            || !self.level_writable
            || gain > 1_000_000
            || self
                .layout()
                .iter()
                .map(|c| c.position)
                .ne(base.channels.iter().map(|c| c.position))
        {
            return None;
        }
        let values = base
            .channels
            .iter()
            .map(|c| (gain as f64 * c.ratio as f64 / 1e12) as f32)
            .collect();
        Some(Property::new(
            CHANNELS,
            Value::ValueArray(ValueArray::Float(values)),
        ))
    }

    pub fn level(&self) -> Option<u32> {
        self.peak()
            .map(|v| (v.cbrt() * FULL_LEVEL as f32).round() as u32)
    }

    pub fn change(&self, cmd: AudioCommand) -> Option<Property> {
        if !self.writable {
            return None;
        }
        match cmd {
            AudioCommand::SetLeft(_)
            | AudioCommand::SetRight(_)
            | AudioCommand::StereoBalance(_)
                if self.level_writable =>
            {
                self.stereo_change(cmd)
            }
            AudioCommand::ToggleMute | AudioCommand::SetMute(_) if self.mute_writable => {
                let before = self.mute?;
                let mute = if let AudioCommand::SetMute(v) = cmd {
                    v
                } else {
                    !before
                };
                Some(Property::new(MUTE, Value::Bool(mute)))
            }
            AudioCommand::SetLevel(_) | AudioCommand::StepLevel(_) if self.level_writable => {
                let old = self.level()?;
                let target = match cmd {
                    AudioCommand::SetLevel(v) if v <= FULL_LEVEL => v,
                    AudioCommand::StepLevel(delta) if delta <= 0 => {
                        old.saturating_add_signed(delta)
                    }
                    AudioCommand::StepLevel(delta) if delta > 0 && old < FULL_LEVEL => {
                        old.saturating_add_signed(delta).min(FULL_LEVEL)
                    }
                    _ => return None,
                };
                let gain = (target as f32 / FULL_LEVEL as f32).powi(3);
                if self.channels.is_empty() {
                    return Some(Property::new(VOLUME, Value::Float(gain)));
                }
                let peak = self.peak()?;
                let channels = self
                    .channels
                    .iter()
                    .map(|v| if peak == 0. { gain } else { v / peak * gain })
                    .collect();
                Some(Property::new(
                    CHANNELS,
                    Value::ValueArray(ValueArray::Float(channels)),
                ))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_preserve_ratios_fractional_levels_and_external_amplification() {
        let mut c = Controls {
            channels: vec![1., 0.25],
            writable: true,
            level_writable: true,
            ..Default::default()
        };
        c.observe(c.change(AudioCommand::StepLevel(-125)).unwrap());
        assert_eq!(c.level(), Some(99875));
        assert_eq!(c.channels[0], 4. * c.channels[1]);
        c.channels = vec![1.728, 0.];
        assert_eq!(c.level(), Some(120000));
        assert!(c.change(AudioCommand::StepLevel(5000)).is_none());
        assert!(c.change(AudioCommand::SetLevel(100001)).is_none());
        c.observe(c.change(AudioCommand::StepLevel(-5000)).unwrap());
        assert_eq!(c.level(), Some(115000));
        assert_eq!(c.channels[1], 0.);
        c.writable = false;
        assert!(c.change(AudioCommand::SetLevel(0)).is_none());
    }

    #[test]
    fn stereo_requires_exact_positions_and_never_touches_mute() {
        let mut c = Controls {
            channels: vec![1., 0.125],
            positions: STEREO.to_vec(),
            mute: Some(true),
            writable: true,
            level_writable: true,
            ..Default::default()
        };
        assert_eq!(c.stereo_levels(), Some([100000, 50000]));
        c.observe(c.change(AudioCommand::SetLeft(25000)).unwrap());
        assert_eq!(c.stereo_levels(), Some([25000, 50000]));
        c.observe(c.change(AudioCommand::StereoBalance(-100000)).unwrap());
        assert_eq!(c.stereo_levels(), Some([50000, 0]));
        c.observe(c.change(AudioCommand::StereoBalance(0)).unwrap());
        assert_eq!(c.stereo_levels(), Some([50000, 50000]));
        assert_eq!(c.mute, Some(true));
        assert!(c.change(AudioCommand::SetRight(100001)).is_none());
        assert!(c.change(AudioCommand::StereoBalance(i32::MIN)).is_none());
        c.channels[0] = 1.1;
        assert!(c.change(AudioCommand::StereoBalance(0)).is_none());
        c.positions.reverse();
        assert!(c.change(AudioCommand::SetLeft(0)).is_none());
    }
}
