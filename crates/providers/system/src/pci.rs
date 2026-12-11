//! What a PCI vendor and device id are called, from the `pci.ids` file the
//! `hwdata` package installs. A GPU announces only two numbers; this is the
//! only place a person-readable name for it exists. Where the file is absent
//! the name falls back to the numbers, so nothing here can fail a listing.

use std::{fs, path::Path};

const LOCATIONS: [&str; 2] = ["usr/share/hwdata/pci.ids", "usr/share/misc/pci.ids"];

pub struct Names {
    text: String,
}

impl Names {
    pub fn load(root: &Path) -> Self {
        let text = LOCATIONS
            .iter()
            .find_map(|location| fs::read_to_string(root.join(location)).ok())
            .unwrap_or_default();
        Self { text }
    }

    #[cfg(test)]
    fn from_text(text: &str) -> Self {
        Self {
            text: text.to_string(),
        }
    }

    /// `AMD Radeon RX 7900 XTX` for `1002`, `744c`: the vendor's short name and
    /// the marketing name PCI ids keep in square brackets, where it has one.
    pub fn gpu(&self, vendor: Option<&str>, device: Option<&str>) -> String {
        let (Some(vendor), Some(device)) = (vendor, device) else {
            return "Graphics adapter".to_string();
        };
        let (vendor_name, device_name) = self.look_up(vendor, device);
        let maker = match vendor {
            "1002" => "AMD".to_string(),
            "10de" => "NVIDIA".to_string(),
            "8086" => "Intel".to_string(),
            _ => vendor_name.clone().unwrap_or_else(|| vendor.to_string()),
        };
        match device_name {
            Some(name) => {
                // `Navi 31 [Radeon RX 7900 XT/7900 XTX]` is better said by the
                // part in brackets.
                let said = name
                    .rsplit_once('[')
                    .and_then(|(_, rest)| rest.strip_suffix(']'))
                    .unwrap_or(&name);
                if said.to_lowercase().starts_with(&maker.to_lowercase()) {
                    said.to_string()
                } else {
                    format!("{maker} {said}")
                }
            }
            None => format!("{maker} graphics ({device})"),
        }
    }

    /// The names the file gives, if it has them. Vendors start a line; their
    /// devices follow, one tab in, until the next vendor.
    fn look_up(&self, vendor: &str, device: &str) -> (Option<String>, Option<String>) {
        let mut lines = self.text.lines();
        let vendor_name = lines.find_map(|line| {
            let (id, name) = line.split_once("  ")?;
            (id == vendor).then(|| name.trim().to_string())
        });
        if vendor_name.is_none() {
            return (None, None);
        }
        let device_name = lines
            .take_while(|line| line.starts_with('\t') || line.starts_with('#') || line.is_empty())
            .find_map(|line| {
                let line = line.strip_prefix('\t')?;
                // A subsystem is two tabs in and is not the device.
                if line.starts_with('\t') {
                    return None;
                }
                let (id, name) = line.split_once("  ")?;
                (id == device).then(|| name.trim().to_string())
            });
        (vendor_name, device_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: &str = "# comment\n\
1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
\t164e  Raphael\n\
\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900M]\n\
\t\t1002 0e3b  Subsystem line that is not a device\n\
10de  NVIDIA Corporation\n\
\t2684  AD102 [GeForce RTX 4090]\n";

    #[test]
    fn the_part_in_brackets_is_the_name_a_person_knows() {
        let names = Names::from_text(IDS);
        assert_eq!(
            names.gpu(Some("1002"), Some("744c")),
            "AMD Radeon RX 7900 XT/7900 XTX/7900M"
        );
        assert_eq!(
            names.gpu(Some("10de"), Some("2684")),
            "NVIDIA GeForce RTX 4090"
        );
    }

    #[test]
    fn a_device_without_brackets_keeps_its_name_under_the_makers() {
        assert_eq!(
            Names::from_text(IDS).gpu(Some("1002"), Some("164e")),
            "AMD Raphael"
        );
    }

    #[test]
    fn a_device_it_has_not_heard_of_is_said_by_its_number() {
        let names = Names::from_text(IDS);
        assert_eq!(names.gpu(Some("1002"), Some("ffff")), "AMD graphics (ffff)");
        assert_eq!(
            Names::from_text("").gpu(Some("1002"), Some("744c")),
            "AMD graphics (744c)"
        );
        assert_eq!(names.gpu(None, None), "Graphics adapter");
    }

    #[test]
    fn a_subsystem_is_not_mistaken_for_a_device() {
        // `0e3b` appears only as a subsystem id under `744c`.
        assert_eq!(
            Names::from_text(IDS).gpu(Some("1002"), Some("0e3b")),
            "AMD graphics (0e3b)"
        );
    }
}
