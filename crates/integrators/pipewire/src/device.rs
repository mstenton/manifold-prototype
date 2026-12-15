//! SPA device parameter inventory. Never address a route by label alone.
use manifold_protocols::*;
use manifold_vocab::Unavailable;
use pipewire as pw;
use pw::spa::{
    param::{ParamInfoFlags, ParamType},
    pod::{
        Object, Pod, Property, Value, ValueArray, deserialize::PodDeserializer,
        serialize::PodSerializer,
    },
    sys as spa,
};
use std::{cell::RefCell, collections::BTreeMap, io::Cursor, rc::Rc};

#[derive(Default)]
struct Params {
    identity: Option<[String; 3]>,
    values: BTreeMap<(u32, u32), Vec<Property>>,
    profile: bool,
    route: bool,
}
impl Params {
    fn values(&self, kind: ParamType) -> impl Iterator<Item = &[Property]> {
        self.values
            .iter()
            .filter(move |((id, _), _)| *id == kind.as_raw())
            .map(|(_, p)| p.as_slice())
    }
    fn choices(&self) -> Vec<DeviceChoice> {
        let mut result = vec![];
        for port in [false, true] {
            let (enumerate, active, index, name, description, available) = if port {
                (
                    ParamType::EnumRoute,
                    ParamType::Route,
                    spa::SPA_PARAM_ROUTE_index,
                    spa::SPA_PARAM_ROUTE_name,
                    spa::SPA_PARAM_ROUTE_description,
                    spa::SPA_PARAM_ROUTE_available,
                )
            } else {
                (
                    ParamType::EnumProfile,
                    ParamType::Profile,
                    spa::SPA_PARAM_PROFILE_index,
                    spa::SPA_PARAM_PROFILE_name,
                    spa::SPA_PARAM_PROFILE_description,
                    spa::SPA_PARAM_PROFILE_available,
                )
            };
            for props in self.values(enumerate) {
                let Some(id) = int(props, index) else {
                    continue;
                };
                let Some(key) = string(props, name) else {
                    continue;
                };
                let label = string(props, description).unwrap_or(key);
                let available = !matches!(get(props,available),Some(Value::Id(v)) if v.0==spa::SPA_PARAM_AVAILABILITY_no);
                let devices = match get(props, spa::SPA_PARAM_ROUTE_devices) {
                    Some(Value::ValueArray(ValueArray::Int(ids))) if port => {
                        ids.iter().copied().map(Some).collect()
                    }
                    _ if port => vec![int(props, spa::SPA_PARAM_ROUTE_device)],
                    _ => vec![None],
                };
                for device in devices {
                    let selected = self.values(active).any(|p| {
                        int(p, index) == Some(id)
                            && (!port || int(p, spa::SPA_PARAM_ROUTE_device) == device)
                    });
                    let writable = if port {
                        self.route
                            && device.is_some_and(|d| {
                                self.values(active)
                                    .any(|p| int(p, spa::SPA_PARAM_ROUTE_device) == Some(d))
                            })
                    } else {
                        self.profile
                    };
                    result.push(DeviceChoice {
                        key: key.into(),
                        description: label.into(),
                        index: id,
                        port,
                        device,
                        selected,
                        writable: writable && available && !selected,
                    });
                }
            }
        }
        result
    }
}
fn get(props: &[Property], key: u32) -> Option<&Value> {
    props.iter().find(|p| p.key == key).map(|p| &p.value)
}
fn int(props: &[Property], key: u32) -> Option<i32> {
    match get(props, key)? {
        Value::Int(n) => Some(*n),
        _ => None,
    }
}
fn string(props: &[Property], key: u32) -> Option<&str> {
    match get(props, key)? {
        Value::String(s) if !s.is_empty() => Some(s),
        _ => None,
    }
}

pub struct Device {
    _listener: pw::device::DeviceListener,
    proxy: pw::device::Device,
    params: Rc<RefCell<Params>>,
}
impl Device {
    pub fn bind(proxy: pw::device::Device, writable: bool) -> Self {
        let params = Rc::new(RefCell::new(Params::default()));
        let info = params.clone();
        let values = params.clone();
        let listener = proxy
            .add_listener_local()
            .info(move |i| {
                if let Some(p) = i.props() {
                    info.borrow_mut().identity = super::graph::properties(
                        p,
                        ["device.vendor.id", "device.product.id", "device.serial"],
                    );
                }
                if i.change_mask()
                    .contains(pw::device::DeviceChangeMask::PARAMS)
                {
                    let can = |id| {
                        writable
                            && i.params()
                                .iter()
                                .any(|p| p.id() == id && p.flags().contains(ParamInfoFlags::WRITE))
                    };
                    info.borrow_mut().profile = can(ParamType::Profile);
                    info.borrow_mut().route = can(ParamType::Route);
                }
            })
            .param(move |_, kind, index, _, pod| {
                let mut values = values.borrow_mut();
                if index == 0 {
                    values.values.retain(|(id, _), _| *id != kind.as_raw());
                }
                if let Some(pod) = pod
                    && let Ok((_, Value::Object(o))) =
                        PodDeserializer::deserialize_from::<Value>(pod.as_bytes())
                {
                    values.values.insert((kind.as_raw(), index), o.properties);
                }
            })
            .register();
        proxy.subscribe_params(&[
            ParamType::EnumProfile,
            ParamType::Profile,
            ParamType::EnumRoute,
            ParamType::Route,
        ]);
        Self {
            _listener: listener,
            proxy,
            params,
        }
    }
    pub fn identity(&self) -> Option<[String; 3]> {
        self.params.borrow().identity.clone()
    }
    pub fn choices(&self) -> Vec<DeviceChoice> {
        self.params.borrow().choices()
    }
    pub fn apply(&self, request: &AudioRequest) -> Result<(), Unavailable> {
        let (kind, type_, properties) = match request.command {
            AudioCommand::SetProfile(index) => (
                ParamType::Profile,
                spa::SPA_TYPE_OBJECT_ParamProfile,
                vec![Property::new(
                    spa::SPA_PARAM_PROFILE_index,
                    Value::Int(index),
                )],
            ),
            AudioCommand::SetPort { index, device } => (
                ParamType::Route,
                spa::SPA_TYPE_OBJECT_ParamRoute,
                vec![
                    Property::new(spa::SPA_PARAM_ROUTE_index, Value::Int(index)),
                    Property::new(spa::SPA_PARAM_ROUTE_device, Value::Int(device)),
                ],
            ),
            _ => return Err(Unavailable::NotApplicable),
        };
        if self
            .choices()
            .iter()
            .filter(|c| c.key == request.target.key.0 && c.command() == Some(request.command))
            .count()
            != 1
        {
            return Err(Unavailable::NotApplicable);
        }
        let props = Value::Object(Object {
            type_,
            id: kind.as_raw(),
            properties,
        });
        let (bytes, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &props)
            .map_err(|_| Unavailable::Failed)?;
        self.proxy.set_param(
            kind,
            0,
            Pod::from_bytes(bytes.get_ref()).ok_or(Unavailable::Failed)?,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_is_bound_to_a_current_device_and_profile_replacement_revokes_it() {
        let mut params = Params {
            profile: true,
            route: true,
            ..Default::default()
        };
        params.values.insert(
            (ParamType::EnumProfile.as_raw(), 0),
            vec![
                Property::new(spa::SPA_PARAM_PROFILE_index, Value::Int(5)),
                Property::new(spa::SPA_PARAM_PROFILE_name, Value::String("stereo".into())),
            ],
        );
        params.values.insert(
            (ParamType::EnumRoute.as_raw(), 0),
            vec![
                Property::new(spa::SPA_PARAM_ROUTE_index, Value::Int(1)),
                Property::new(
                    spa::SPA_PARAM_ROUTE_name,
                    Value::String("headphones".into()),
                ),
                Property::new(
                    spa::SPA_PARAM_ROUTE_devices,
                    Value::ValueArray(ValueArray::Int(vec![4, 8])),
                ),
            ],
        );
        let current = |id| {
            vec![
                Property::new(spa::SPA_PARAM_ROUTE_index, Value::Int(3)),
                Property::new(spa::SPA_PARAM_ROUTE_device, Value::Int(id)),
            ]
        };
        params
            .values
            .insert((ParamType::Route.as_raw(), 0), current(4));
        let commands = |p: &Params| {
            p.choices()
                .iter()
                .filter_map(DeviceChoice::command)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            commands(&params),
            [
                AudioCommand::SetProfile(5),
                AudioCommand::SetPort {
                    index: 1,
                    device: 4
                }
            ]
        );
        params.values.insert(
            (ParamType::Profile.as_raw(), 0),
            vec![Property::new(spa::SPA_PARAM_PROFILE_index, Value::Int(5))],
        );
        params
            .values
            .insert((ParamType::Route.as_raw(), 0), current(8));
        assert_eq!(
            commands(&params),
            [AudioCommand::SetPort {
                index: 1,
                device: 8
            }]
        );
        params.route = false;
        assert!(commands(&params).is_empty());
    }
}
