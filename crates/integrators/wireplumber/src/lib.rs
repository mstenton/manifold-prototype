//! WirePlumber policy metadata. Runs inside the confined PipeWire worker.
use manifold_protocols::*;
use manifold_vocab::Unavailable;
use pipewire as pw;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const CURRENT: &str = "sm-settings";
const SCHEMA: &str = "schema-sm-settings";
const SAVED: &str = "persistent-sm-settings";
const DUCK: &str = "linking.role-based.duck-level";
const SWITCHES: &[&str] = &[
    "bluetooth.autoswitch-to-headset-profile",
    "linking.pause-playback",
    "device.routes.mute-on-alsa-playback-removed",
    "device.routes.mute-on-bluetooth-playback-removed",
    "node.features.audio.mono",
    "node.restore-default-targets",
    "device.restore-profile",
    "device.restore-routes",
    "node.stream.restore-props",
    "node.stream.restore-target",
    "linking.allow-moving-streams",
    "linking.follow-default-target",
];

struct Store {
    _listener: pw::metadata::MetadataListener,
    proxy: pw::metadata::Metadata,
    name: String,
    live: LiveObject,
    writable: bool,
    fields: Rc<RefCell<BTreeMap<String, String>>>,
}
#[derive(Default)]
pub struct Settings(BTreeMap<u32, Store>);
fn field<'a>(schema: &'a str, key: &str) -> Option<&'a str> {
    // WirePlumber publishes relaxed SPA JSON. Accept only its simple
    // line-oriented scalar declarations. Unknown forms remain read-only.
    schema
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().trim_end_matches(',').trim_matches('"'))
}
fn describe(key: &str, schema: &str, raw: &str, live: LiveObject) -> Option<AudioSetting> {
    let boolean = field(schema, "type") == Some("bool");
    let default_value = field(schema, "default")?;
    let valid = if boolean {
        SWITCHES.contains(&key)
            && raw.parse::<bool>().is_ok()
            && default_value.parse::<bool>().is_ok()
    } else {
        key == DUCK
            && field(schema, "type") == Some("float")
            && field(schema, "min")?.parse::<f64>().ok() == Some(0.)
            && field(schema, "max")?.parse::<f64>().ok() == Some(1.)
            && [raw, default_value]
                .iter()
                .all(|s| s.parse::<f64>().is_ok_and(|v| (0.0..=1.0).contains(&v)))
    };
    Some(AudioSetting {
        target: AudioTarget {
            key: NodeKey(key.into()),
            live,
        },
        name: field(schema, "name")?.into(),
        description: field(schema, "description").unwrap_or_default().into(),
        current: raw.into(),
        default_value: default_value.into(),
        saved: None,
        writable: valid,
        persistent: false,
        boolean,
    })
}
impl Settings {
    pub fn recognizes(name: &str) -> bool {
        matches!(name, CURRENT | SCHEMA | SAVED)
    }
    pub fn bind(
        &mut self,
        id: u32,
        name: &str,
        live: LiveObject,
        writable: bool,
        proxy: pw::metadata::Metadata,
    ) {
        let fields = Rc::new(RefCell::new(BTreeMap::new()));
        let data = fields.clone();
        let listener = proxy
            .add_listener_local()
            .property(move |subject, key, _, value| {
                if subject != 0 {
                    return 0;
                }
                let mut map = data.borrow_mut();
                if let Some(key) = key {
                    if key.len() > 256 || key.contains("camera") {
                        return 0;
                    }
                    if let Some(value) = value
                        .filter(|v| v.len() <= 8192 && (map.len() < 128 || map.contains_key(key)))
                    {
                        map.insert(key.to_string(), value.to_string());
                    } else {
                        map.remove(key);
                    }
                } else {
                    map.clear();
                }
                0
            })
            .register();
        self.0.insert(
            id,
            Store {
                _listener: listener,
                proxy,
                name: name.into(),
                live,
                writable,
                fields,
            },
        );
    }
    pub fn remove(&mut self, id: u32) {
        self.0.remove(&id);
    }
    fn store(&self, name: &str) -> Option<&Store> {
        let mut found = self.0.values().filter(|s| s.name == name);
        let one = found.next()?;
        found.next().is_none().then_some(one)
    }
    pub fn inventory(&self) -> Vec<AudioSetting> {
        let (Some(current), Some(schema)) = (self.store(CURRENT), self.store(SCHEMA)) else {
            return vec![];
        };
        let saved = self.store(SAVED);
        current
            .fields
            .borrow()
            .iter()
            .filter_map(|(key, value)| {
                let mut setting =
                    describe(key, schema.fields.borrow().get(key)?, value, current.live)?;
                setting.writable &= current.writable;
                setting.persistent = setting.writable && saved.is_some_and(|s| s.writable);
                setting.saved = saved.and_then(|s| s.fields.borrow().get(key).cloned());
                Some(setting)
            })
            .collect()
    }
    pub fn apply(&self, request: &AudioRequest) -> Result<(), Unavailable> {
        let setting = self
            .inventory()
            .into_iter()
            .find(|s| s.writable && s.target == request.target)
            .ok_or(Unavailable::NotApplicable)?;
        let (store, value) = match request.command {
            AudioCommand::SetPreference(v) if setting.boolean => (CURRENT, Some(v.to_string())),
            AudioCommand::SetDuckLevel(v) if setting.target.key.0 == DUCK && v <= FULL_LEVEL => {
                (CURRENT, Some((v as f64 / FULL_LEVEL as f64).to_string()))
            }
            AudioCommand::ResetPreference => (CURRENT, Some(setting.default_value)),
            AudioCommand::SavePreference if setting.persistent => (SAVED, Some(setting.current)),
            AudioCommand::ForgetPreference if setting.persistent => (SAVED, None),
            _ => return Err(Unavailable::NotApplicable),
        };
        let proxy = &self.store(store).ok_or(Unavailable::NotRunning)?.proxy;
        proxy.set_property(
            0,
            &setting.target.key.0,
            value.as_ref().map(|_| "Spa:String:JSON"),
            value.as_deref(),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_require_known_keys_and_matching_domains() {
        let live = LiveObject {
            generation: 1,
            serial: 2,
        };
        let flag = "type = bool\nname = Pause\ndefault = true";
        let duck = "type = float\nname = Duck\ndefault = 0.3\nmin = 0\nmax = 1";
        let writable = |key: &str, schema: &str, raw: &str| {
            describe(key, schema, raw, live).is_some_and(|s| s.writable)
        };
        assert!(writable(SWITCHES[1], flag, "false"));
        assert!(!writable("other", flag, "true"));
        assert!(!writable(DUCK, flag, "true"));
        assert!(writable(DUCK, duck, "0.5"));
        for value in ["NaN", "-0.1", "1.01", "true"] {
            assert!(!writable(DUCK, duck, value));
        }
        assert!(!writable(DUCK, &duck.replace("max = 1", "max = 2"), "0"));
        assert!(!writable(DUCK, &duck.replace("min", "missing"), "0"));
    }
}
