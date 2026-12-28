//! What the process may not do. All of it is taken before the document comes, and can't be given back.
//!
//! The window ends the process when it takes too long. The memory it can only limit itself, and only Linux lets it. There
//! it also can't reach the network or start a program, and it reads nothing but fonts and libraries. On other systems
//! none of that is done yet.

/// Takes the limits of this system. An error is one that leaves the process without a limit on memory or able to reach
/// the network.
#[cfg(not(target_os = "linux"))]
pub fn take() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn take() -> Result<(), String> {
    linux::end_with_the_window()?;
    linux::memory()?;
    linux::files();
    linux::calls()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr,
        path_beneath_rules,
    };
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};

    use crate::limits::MEMORY;

    fn done(result: libc::c_int) -> Result<(), String> {
        if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
    }

    /// The process also ends when its pipe does. This is for a window that is killed while the pipe is full.
    pub fn end_with_the_window() -> Result<(), String> {
        // SAFETY: it only takes numbers.
        done(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) })
    }

    pub fn memory() -> Result<(), String> {
        let limit = |what, most: u64| {
            let limit = libc::rlimit { rlim_cur: most, rlim_max: most };
            // SAFETY: `limit` lives through the call.
            done(unsafe { libc::setrlimit(what, &raw const limit) })
        };
        // What it can write to. The whole address space would count the program and the stacks of threads too.
        limit(libc::RLIMIT_DATA, MEMORY)?;
        limit(libc::RLIMIT_CORE, 0)?;
        limit(libc::RLIMIT_FSIZE, 0)
    }

    /// Reads fonts and what the system needs for them, and nothing else. Not every kernel has this, and [`calls`] holds
    /// without it.
    pub fn files() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let fonts = [".fonts", ".local/share/fonts", ".config/fontconfig", ".cache/fontconfig"];
        let system =
            ["/usr", "/lib", "/lib64", "/etc/fonts", "/etc/ld.so.cache", "/nix/store", "/var/cache/fontconfig"];
        let readable = system.into_iter().map(PathBuf::from);
        let readable = readable.chain(home.into_iter().flat_map(|home| fonts.map(|fonts| home.join(fonts))));
        let abi = ABI::V5;
        let ruled = Ruleset::default()
            .set_compatibility(CompatLevel::BestEffort)
            .handle_access(AccessFs::from_all(abi))
            .and_then(|rules| rules.handle_access(AccessNet::from_all(abi)))
            .and_then(Ruleset::create)
            // `path_beneath_rules` leaves out what isn't there.
            .and_then(|rules| rules.add_rules(path_beneath_rules(readable, AccessFs::from_read(abi))))
            .and_then(landlock::RulesetCreated::restrict_self);
        if let Err(problem) = ruled {
            eprintln!("The process for a PDF can read files: {problem}");
        }
    }

    /// No network, no other programs, and no way around that. A call that isn't allowed fails.
    pub fn calls() -> Result<(), String> {
        let never = [
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_io_uring_setup,
            libc::SYS_bpf,
            libc::SYS_mount,
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_keyctl,
            libc::SYS_userfaultfd,
            libc::SYS_perf_event_open,
        ];
        let rules: BTreeMap<i64, Vec<_>> = never.into_iter().map(|call| (call, Vec::new())).collect();
        let arch = TargetArch::try_from(std::env::consts::ARCH).map_err(|problem| problem.to_string())?;
        let refused = SeccompAction::Errno(libc::EPERM as u32);
        let filter = SeccompFilter::new(rules, SeccompAction::Allow, refused, arch);
        let filter: BpfProgram = filter.and_then(TryInto::try_into).map_err(|problem| problem.to_string())?;
        seccompiler::apply_filter(&filter).map_err(|problem| problem.to_string())
    }
}
