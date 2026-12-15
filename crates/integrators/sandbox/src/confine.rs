//! What a worker may touch, and the kernel's refusal of everything else.

use std::path::PathBuf;

use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, PathBeneath, PathFd,
    Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope,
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
    /// Unix sockets it may connect to, by path. None means none: not the
    /// session bus, not the agents, not another process's socket.
    pub sockets: Vec<PathBuf>,
    /// Explicit directory grants for protocols with per-instance subdirectories.
    pub socket_dirs: Vec<PathBuf>,
}

/// Confines this process, for good. It fails unless the kernel enforces every
/// part of `manifest`: a kernel too old to refuse network access does not get a
/// worker that can use the network, it gets no worker (§15, security is
/// structural).
///
/// Order matters and is not negotiable: `no_new_privs` first so that nothing the
/// worker runs can regain privilege, a core dump refused, then the ruleset.
pub fn confine(manifest: &Manifest) -> Result<(), String> {
    restrict(manifest, true)
}

pub(crate) fn restrict(manifest: &Manifest, executable: bool) -> Result<(), String> {
    rustix::thread::set_no_new_privs(true).map_err(|e| format!("no_new_privs: {e}"))?;
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .map_err(|e| format!("dumpable: {e}"))?;

    // The newest rights this was written against: pathname Unix sockets are
    // only refused from ABI 9, and without that a confined worker could still
    // reach the session bus, which can start programs.
    let abi = ABI::V9;
    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(abi))
        .map_err(|e| e.to_string())?
        .handle_access(AccessNet::from_all(abi))
        .map_err(|e| e.to_string())?
        // Abstract Unix sockets and signals to other processes: outside it.
        .scope(Scope::from_all(abi))
        .map_err(|e| e.to_string())?
        .create()
        .map_err(|e| e.to_string())?;

    let mut read = AccessFs::from_read(abi);
    if !executable {
        read &= !AccessFs::Execute;
    }
    // Writing a file is not connecting to a socket there.
    let write = AccessFs::from_all(abi) & !AccessFs::ResolveUnix;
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
    // Check the descriptor actually given to Landlock. A path swapped for
    // a directory or symlink must never turn one socket into a subtree.
    for path in &manifest.sockets {
        use rustix::fs::{FileType, Mode, OFlags, fstat, open};
        let Ok(fd) = open(
            path,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            continue;
        };
        let stat = fstat(&fd).map_err(|e| e.to_string())?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Socket {
            return Err(format!("{} is not a socket", path.display()));
        }
        ruleset = ruleset
            .add_rule(PathBeneath::new(fd, AccessFs::ResolveUnix))
            .map_err(|e| e.to_string())?;
    }
    for path in &manifest.socket_dirs {
        let Ok(fd) = PathFd::new(path) else { continue };
        ruleset = ruleset
            .add_rule(PathBeneath::new(fd, AccessFs::ResolveUnix))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for port in &manifest.connect {
        ruleset = ruleset
            .add_rule(NetPort::new(*port, AccessNet::ConnectTcp))
            .map_err(|e| e.to_string())?;
    }
    let status = ruleset.restrict_self().map_err(|e| e.to_string())?;
    if status.ruleset != RulesetStatus::FullyEnforced {
        return Err("the kernel did not enforce the whole manifest".into());
    }
    // Last, because it forbids the calls the ruleset was built with.
    filter()
}

/// System calls no worker has a reason to make, refused with `EPERM`.
///
/// This is a deny list and not an allow list, on purpose and with its cost
/// stated: a worker runs `curl` and `yt-dlp` (a Python program), whose full set
/// of calls changes with their versions and the libraries under them, so an
/// allow list would break on an update or, worse, be loosened until it did not.
/// What this removes is what turns a compromised worker into something more: tracing
/// or reading another process, loading kernel code, mounting, namespaces, `bpf`,
/// keyrings (the notification key is in one), `io_uring` (which can issue calls the
/// filter never sees), changing the clock or rebooting. Filesystem and network
/// limits are the ruleset's, not this filter's.
///
/// Also refused: datagram sockets on IP, which is how data leaves by DNS or UDP
/// where TCP is limited to one port, and raw packet and vsock sockets.
fn filter() -> Result<(), String> {
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule, TargetArch,
    };
    use std::collections::BTreeMap;

    const DENIED: &[i64] = &[
        libc_nr::PTRACE,
        libc_nr::PROCESS_VM_READV,
        libc_nr::PROCESS_VM_WRITEV,
        libc_nr::PIDFD_GETFD,
        libc_nr::KCMP,
        libc_nr::MOUNT,
        libc_nr::UMOUNT2,
        libc_nr::PIVOT_ROOT,
        libc_nr::CHROOT,
        libc_nr::MOVE_MOUNT,
        libc_nr::OPEN_TREE,
        libc_nr::FSOPEN,
        libc_nr::FSCONFIG,
        libc_nr::FSMOUNT,
        libc_nr::FSPICK,
        libc_nr::MOUNT_SETATTR,
        libc_nr::OPEN_BY_HANDLE_AT,
        libc_nr::KEXEC_LOAD,
        libc_nr::KEXEC_FILE_LOAD,
        libc_nr::INIT_MODULE,
        libc_nr::FINIT_MODULE,
        libc_nr::DELETE_MODULE,
        libc_nr::BPF,
        libc_nr::PERF_EVENT_OPEN,
        libc_nr::KEYCTL,
        libc_nr::ADD_KEY,
        libc_nr::REQUEST_KEY,
        libc_nr::USERFAULTFD,
        libc_nr::IO_URING_SETUP,
        libc_nr::IO_URING_ENTER,
        libc_nr::IO_URING_REGISTER,
        libc_nr::UNSHARE,
        libc_nr::SETNS,
        libc_nr::REBOOT,
        libc_nr::SWAPON,
        libc_nr::SWAPOFF,
        libc_nr::ACCT,
        libc_nr::SETTIMEOFDAY,
        libc_nr::CLOCK_SETTIME,
        libc_nr::CLOCK_ADJTIME,
        libc_nr::ADJTIMEX,
        libc_nr::SETHOSTNAME,
        libc_nr::SETDOMAINNAME,
        #[cfg(target_arch = "x86_64")]
        libc_nr::IOPL,
        #[cfg(target_arch = "x86_64")]
        libc_nr::IOPERM,
        libc_nr::QUOTACTL,
    ];
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        DENIED.iter().map(|call| (*call, Vec::new())).collect();

    let arg = |index: u8, op, value: u64| {
        SeccompCondition::new(index, SeccompCmpArgLen::Dword, op, value)
    };
    let mut sockets = Vec::new();
    // socket(domain, type, ..): UDP and raw on IPv4 and IPv6. The type's low
    // bits are the kind; the rest are flags such as SOCK_CLOEXEC.
    for domain in [libc_nr::AF_INET, libc_nr::AF_INET6] {
        for kind in [libc_nr::SOCK_DGRAM, libc_nr::SOCK_RAW] {
            sockets.push(
                SeccompRule::new(vec![
                    arg(0, SeccompCmpOp::Eq, domain).map_err(|e| e.to_string())?,
                    SeccompCondition::new(
                        1,
                        SeccompCmpArgLen::Dword,
                        SeccompCmpOp::MaskedEq(0xf),
                        kind,
                    )
                    .map_err(|e| e.to_string())?,
                ])
                .map_err(|e| e.to_string())?,
            );
        }
    }
    for domain in [libc_nr::AF_PACKET, libc_nr::AF_VSOCK] {
        sockets.push(
            SeccompRule::new(vec![
                arg(0, SeccompCmpOp::Eq, domain).map_err(|e| e.to_string())?,
            ])
            .map_err(|e| e.to_string())?,
        );
    }
    rules.insert(libc_nr::SOCKET, sockets);

    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(libc_nr::EPERM as u32),
        TargetArch::try_from(std::env::consts::ARCH).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let program: BpfProgram = filter
        .try_into()
        .map_err(|e: seccompiler::BackendError| e.to_string())?;
    seccompiler::apply_filter_all_threads(&program).map_err(|e| e.to_string())
}

/// The numbers, for x86-64 and aarch64 alike through the `libc` crate.
mod libc_nr {
    pub const EPERM: i32 = libc::EPERM;
    pub const AF_INET: u64 = libc::AF_INET as u64;
    pub const AF_INET6: u64 = libc::AF_INET6 as u64;
    pub const AF_PACKET: u64 = libc::AF_PACKET as u64;
    pub const AF_VSOCK: u64 = libc::AF_VSOCK as u64;
    pub const SOCK_DGRAM: u64 = libc::SOCK_DGRAM as u64;
    pub const SOCK_RAW: u64 = libc::SOCK_RAW as u64;
    pub const SOCKET: i64 = libc::SYS_socket;
    pub const PTRACE: i64 = libc::SYS_ptrace;
    pub const PROCESS_VM_READV: i64 = libc::SYS_process_vm_readv;
    pub const PROCESS_VM_WRITEV: i64 = libc::SYS_process_vm_writev;
    pub const PIDFD_GETFD: i64 = libc::SYS_pidfd_getfd;
    pub const KCMP: i64 = libc::SYS_kcmp;
    pub const MOUNT: i64 = libc::SYS_mount;
    pub const UMOUNT2: i64 = libc::SYS_umount2;
    pub const PIVOT_ROOT: i64 = libc::SYS_pivot_root;
    pub const CHROOT: i64 = libc::SYS_chroot;
    pub const MOVE_MOUNT: i64 = libc::SYS_move_mount;
    pub const OPEN_TREE: i64 = libc::SYS_open_tree;
    pub const FSOPEN: i64 = libc::SYS_fsopen;
    pub const FSCONFIG: i64 = libc::SYS_fsconfig;
    pub const FSMOUNT: i64 = libc::SYS_fsmount;
    pub const FSPICK: i64 = libc::SYS_fspick;
    pub const MOUNT_SETATTR: i64 = libc::SYS_mount_setattr;
    pub const OPEN_BY_HANDLE_AT: i64 = libc::SYS_open_by_handle_at;
    pub const KEXEC_LOAD: i64 = libc::SYS_kexec_load;
    pub const KEXEC_FILE_LOAD: i64 = libc::SYS_kexec_file_load;
    pub const INIT_MODULE: i64 = libc::SYS_init_module;
    pub const FINIT_MODULE: i64 = libc::SYS_finit_module;
    pub const DELETE_MODULE: i64 = libc::SYS_delete_module;
    pub const BPF: i64 = libc::SYS_bpf;
    pub const PERF_EVENT_OPEN: i64 = libc::SYS_perf_event_open;
    pub const KEYCTL: i64 = libc::SYS_keyctl;
    pub const ADD_KEY: i64 = libc::SYS_add_key;
    pub const REQUEST_KEY: i64 = libc::SYS_request_key;
    pub const USERFAULTFD: i64 = libc::SYS_userfaultfd;
    pub const IO_URING_SETUP: i64 = libc::SYS_io_uring_setup;
    pub const IO_URING_ENTER: i64 = libc::SYS_io_uring_enter;
    pub const IO_URING_REGISTER: i64 = libc::SYS_io_uring_register;
    pub const UNSHARE: i64 = libc::SYS_unshare;
    pub const SETNS: i64 = libc::SYS_setns;
    pub const REBOOT: i64 = libc::SYS_reboot;
    pub const SWAPON: i64 = libc::SYS_swapon;
    pub const SWAPOFF: i64 = libc::SYS_swapoff;
    pub const ACCT: i64 = libc::SYS_acct;
    pub const SETTIMEOFDAY: i64 = libc::SYS_settimeofday;
    pub const CLOCK_SETTIME: i64 = libc::SYS_clock_settime;
    pub const CLOCK_ADJTIME: i64 = libc::SYS_clock_adjtime;
    pub const ADJTIMEX: i64 = libc::SYS_adjtimex;
    pub const SETHOSTNAME: i64 = libc::SYS_sethostname;
    pub const SETDOMAINNAME: i64 = libc::SYS_setdomainname;
    #[cfg(target_arch = "x86_64")]
    pub const IOPL: i64 = libc::SYS_iopl;
    #[cfg(target_arch = "x86_64")]
    pub const IOPERM: i64 = libc::SYS_ioperm;
    pub const QUOTACTL: i64 = libc::SYS_quotactl;
}
