//! The names of the system domain's live values, written once.
//!
//! The system Provider lists a card for each thing the machine has and binds
//! it to a live value by name; the system Integrator serves that name (§6.2).
//! Neither knows the other (§5.2), so the names are agreed here, in a type both
//! may use. Before this, each wrote them with `format!` and a test that could
//! see both was the only thing keeping them in step.
//!
//! This is plain text on purpose: a protocol crate depends on no other role,
//! the vocabulary included. Whether a name is well formed (§6.2) is the
//! vocabulary's to say, and each end asks it; what the families are, and how
//! many members name one value of each, is agreed here.

/// A family of live values, one for each thing the machine has. Which
/// members exist is not known when the program starts, and a device may be
/// plugged in while it runs, so a member is never listed ahead of time: it is
/// named, and whoever serves the family says whether it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemFamily {
    /// A temperature sensor: its chip and its file, `hwmon3`, `temp1`.
    Temp,
    Fan,
    Power,
    /// A graphics card's busy figure, and its video memory: `card1`.
    Gpu,
    Vram,
    /// A block device: `nvme0n1`.
    Io,
    /// A network interface: `wlp9s0`.
    Net,
    /// A battery: `BAT0`.
    Battery,
}

impl SystemFamily {
    pub const ALL: [SystemFamily; 8] = [
        SystemFamily::Temp,
        SystemFamily::Fan,
        SystemFamily::Power,
        SystemFamily::Gpu,
        SystemFamily::Vram,
        SystemFamily::Io,
        SystemFamily::Net,
        SystemFamily::Battery,
    ];

    /// The family's name, which is what comes before the first `/`.
    pub fn family(self) -> &'static str {
        match self {
            Self::Temp => "system.temp",
            Self::Fan => "system.fan",
            Self::Power => "system.power",
            Self::Gpu => "system.gpu",
            Self::Vram => "system.vram",
            Self::Io => "system.io",
            Self::Net => "system.net",
            Self::Battery => "system.battery",
        }
    }

    /// How many members name one value of this family: a chip and a sensor for
    /// what hwmon reports, and one name for the rest.
    pub fn arity(self) -> usize {
        match self {
            Self::Temp | Self::Fan | Self::Power => 2,
            _ => 1,
        }
    }

    /// The family a name's first part says it is, if it is one of this
    /// domain's.
    pub fn of(family: &str) -> Option<SystemFamily> {
        Self::ALL.into_iter().find(|known| known.family() == family)
    }

    /// Whether `members` are the right number to name one value of this family.
    pub fn fits(self, members: &[&str]) -> bool {
        members.len() == self.arity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_is_found_by_its_own_name_and_no_two_share_one() {
        for family in SystemFamily::ALL {
            assert_eq!(SystemFamily::of(family.family()), Some(family));
            assert!(family.fits(&["a", "b"][..family.arity()]));
            assert!(!family.fits(&["a", "b", "c"]));
            assert!(!family.fits(&[]));
        }
        let names: std::collections::BTreeSet<_> = SystemFamily::ALL
            .iter()
            .map(|family| family.family())
            .collect();
        assert_eq!(names.len(), SystemFamily::ALL.len());
    }

    #[test]
    fn what_is_not_a_family_of_this_domain_is_not_found() {
        assert_eq!(SystemFamily::of("music.player"), None);
        // A fixed name is not a family with members.
        assert_eq!(SystemFamily::of("system.memory"), None);
        assert_eq!(SystemFamily::of(""), None);
    }
}
