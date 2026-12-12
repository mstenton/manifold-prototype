//! What a worker may touch, and the kernel's refusal of everything else.

use std::path::PathBuf;

use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, PathBeneath, PathFd,
    Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
};

/// A worker's permissions, fixed by the program that starts it and never by
/// anything the worker reads. There is no "unconfined" value of this.
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    /// Directories whose files it may read and run programs from.
    pub read: Vec<PathBuf>,
    /// Directories it may also write in.
    pub write: Vec<PathBuf>,
    /// TCP ports it may connect to. No port, no network.
    pub connect: Vec<u16>,
}

/// Confines this process, for good. It fails unless the kernel enforces every
/// part of `manifest`: a kernel too old to refuse network access does not get a
/// worker that can use the network, it gets no worker (§15, security is
/// structural).
///
/// Order matters and is not negotiable: `no_new_privs` first so that nothing the
/// worker runs can regain privilege, a core dump refused, then the ruleset.
pub fn confine(manifest: &Manifest) -> Result<(), String> {
    rustix::thread::set_no_new_privs(true).map_err(|e| format!("no_new_privs: {e}"))?;
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .map_err(|e| format!("dumpable: {e}"))?;

    let abi = ABI::V4;
    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(abi))
        .map_err(|e| e.to_string())?
        .handle_access(AccessNet::from_all(abi))
        .map_err(|e| e.to_string())?
        .create()
        .map_err(|e| e.to_string())?;

    let read = AccessFs::from_read(abi);
    let write = AccessFs::from_all(abi);
    for (paths, access) in [(&manifest.read, read), (&manifest.write, write)] {
        for path in paths {
            // A path that is not there grants nothing, and is not an error: a
            // system without `/lib64` is not one the worker cannot run on.
            let Ok(fd) = PathFd::new(path) else { continue };
            // A file takes only the rights that mean something for a file.
            let access = if path.is_dir() {
                access
            } else {
                access & AccessFs::from_file(abi)
            };
            ruleset = ruleset
                .add_rule(PathBeneath::new(fd, access))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    for port in &manifest.connect {
        ruleset = ruleset
            .add_rule(NetPort::new(*port, AccessNet::ConnectTcp))
            .map_err(|e| e.to_string())?;
    }
    let status = ruleset.restrict_self().map_err(|e| e.to_string())?;
    if status.ruleset == RulesetStatus::FullyEnforced {
        Ok(())
    } else {
        Err("the kernel did not enforce the whole manifest".into())
    }
}
