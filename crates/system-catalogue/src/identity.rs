//! Persistent surface identities are separate from current lease addresses (§6.2).
use std::path::Path;

pub fn stable(sys: &Path, subscription: &str) -> Option<String> {
    let parts: Vec<_> = subscription.split('/').collect();
    let (family, device, suffix) = match parts.as_slice() {
        [family, _] if family.starts_with("system.fs_") => return Some(subscription.into()),
        [
            family @ ("system.io" | "system.read" | "system.write" | "system.reads"
            | "system.writes" | "system.busy"),
            disk,
        ] => {
            let dir = sys.join("block").join(disk);
            let id = std::fs::read_to_string(dir.join("wwid"))
                .or_else(|_| std::fs::read_to_string(dir.join("device/wwid")))
                .ok()?;
            return (!id.trim().is_empty()).then(|| format!("{family}:{}", id.trim()));
        }
        [fixed] => return Some(fixed.to_string()),
        ["system.core" | "system.clock", _] => return Some(subscription.into()),
        [
            family @ ("system.net" | "system.rx_bytes" | "system.tx_bytes" | "system.rx_rate"
            | "system.tx_rate" | "system.rx_packets" | "system.tx_packets"
            | "system.rx_errors" | "system.tx_errors" | "system.rx_dropped"
            | "system.tx_dropped" | "system.carrier"),
            interface,
        ] => (
            *family,
            sys.join("class/net").join(interface).join("device"),
            String::new(),
        ),
        [family @ ("system.gpu" | "system.vram" | "system.gtt"), card] => (
            *family,
            sys.join("class/drm").join(card).join("device"),
            String::new(),
        ),
        [family, chip, channel] => {
            let dir = sys.join("class/hwmon").join(chip);
            let driver = std::fs::read_to_string(dir.join("name")).ok()?;
            let driver = driver.trim();
            if driver.is_empty() || driver.contains(':') {
                return None;
            }
            (*family, dir.join("device"), format!(":{driver}:{channel}"))
        }
        _ => return None,
    };
    let path = device.canonicalize().ok()?;
    let path = path
        .strip_prefix(sys.canonicalize().ok()?.join("devices"))
        .ok()?
        .to_str()?;
    // These paths include probe-order numbers. Keep them local until a
    // durable hardware identifier is available.
    if path.is_empty()
        || path.split('/').any(|p| {
            p == "virtual"
                || p.starts_with("usb")
                || p.starts_with("nvme")
                || p.starts_with("hwmon")
        })
    {
        return None;
    }
    Some(format!("{family}:{path}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn renumbering_preserves_identity_but_reusing_the_slot_does_not() {
        let sys = std::env::temp_dir().join(format!("system-id-{}", std::process::id()));
        let chip = sys.join("class/hwmon/hwmon1");
        fs::create_dir_all(&chip).unwrap();
        fs::create_dir_all(sys.join("devices/pci/a")).unwrap();
        fs::write(chip.join("name"), "amdgpu\n").unwrap();
        symlink(sys.join("devices/pci/a"), chip.join("device")).unwrap();
        let before = stable(&sys, "system.temp/hwmon1/temp1").unwrap();
        let moved = sys.join("class/hwmon/hwmon5");
        fs::rename(&chip, &moved).unwrap();
        assert_eq!(stable(&sys, "system.temp/hwmon5/temp1").unwrap(), before);
        assert_ne!(stable(&sys, "system.temp/hwmon5/temp2").unwrap(), before);
        fs::remove_file(moved.join("device")).unwrap();
        fs::create_dir_all(sys.join("devices/pci/b")).unwrap();
        symlink(sys.join("devices/pci/b"), moved.join("device")).unwrap();
        assert_ne!(stable(&sys, "system.temp/hwmon5/temp1").unwrap(), before);
        fs::remove_dir_all(sys).unwrap();
    }
}
