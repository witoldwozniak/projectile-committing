//! What the process may not do. All of it is taken before the document comes, and can't be given back.
//!
//! The window ends the process when it takes too long. The memory it can only limit itself, and only Linux lets it. There
//! it is also shut in, for the day when a document finds an error in the engine that runs its own code:
//!
//! - The files of the computer can't be read or changed, but for some, which can be read: libraries, everything in the folders for fonts,
//!   and behind links, also when such a folder is one itself, files that are named like fonts and the names in folders
//!   ([`super::fonts`]). This is Landlock,
//!   and a kernel that doesn't have it, or not enough of it, gets no PDFs at all: [`Problem::Unprotected`].
//! - Only the calls to the system that reading a PDF needs are let through ([`linux::calls`]). There are no sockets, no
//!   other processes, and no signals to them.
//! - Nothing that the window had open is open here, and other programs of the user can't look into it.
//!
//! On other systems none of that is done yet.

pub enum Problem {
    /// This system can't shut the process in.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    Unprotected(String),
    #[cfg_attr(not(target_os = "linux"), expect(dead_code))]
    Failed(String),
}

/// Takes the limits of this system.
#[cfg(not(target_os = "linux"))]
pub fn take() -> Result<(), Problem> {
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn take() -> Result<(), Problem> {
    linux::alone().map_err(Problem::Failed)?;
    linux::memory().map_err(Problem::Failed)?;
    linux::files().map_err(Problem::Unprotected)?;
    linux::calls().map_err(Problem::Unprotected)
}

#[cfg(target_os = "linux")]
pub mod linux {
    use std::collections::BTreeMap;
    use std::fs::File;
    use std::path::PathBuf;

    use landlock::{
        ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, PathBeneath, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetError, RulesetStatus, Scope, path_beneath_rules,
    };
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
        TargetArch,
    };

    use crate::engine::fonts;
    use crate::limits::MEMORY;

    fn done(result: libc::c_long) -> Result<(), String> {
        if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
    }

    /// Nothing of the window is left here, and nobody looks in.
    pub fn alone() -> Result<(), String> {
        // SAFETY: these only take numbers. Nothing here has opened anything yet that could be closed under it.
        unsafe {
            // The process also ends when its pipe does. This is for a window that is killed while the pipe is full.
            done(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL).into())?;
            done(libc::prctl(libc::PR_SET_DUMPABLE, 0).into())?;
            done(libc::syscall(libc::SYS_close_range, 3, u32::MAX, 0))
        }
    }

    pub fn memory() -> Result<(), String> {
        let limit = |what, most: u64| {
            let limit = libc::rlimit { rlim_cur: most, rlim_max: most };
            // SAFETY: `limit` lives through the call.
            done(unsafe { libc::setrlimit(what, &raw const limit) }.into())
        };
        // What it can write to. The whole address space would count the program and what threads reserve too. Memory that
        // is shared isn't counted, so `calls` lets none be made.
        limit(libc::RLIMIT_DATA, MEMORY)?;
        limit(libc::RLIMIT_CORE, 0)?;
        limit(libc::RLIMIT_FSIZE, 0)
    }

    /// Reads fonts and what the system needs for them, and nothing else. An error when files could still be read, changed
    /// or emptied.
    pub fn files() -> Result<(), String> {
        let fonts = fonts::folders(|name| std::env::var_os(name).map(PathBuf::from));
        // The place it really has, as that of the folders is compared with it.
        let home = std::env::var_os("HOME").and_then(|home| std::fs::canonicalize(home).ok()).unwrap_or_default();
        let linked = fonts::linked(&fonts, &home);
        let system =
            ["/usr", "/lib", "/lib64", "/etc/fonts", "/etc/ld.so.cache", "/nix/store", "/var/cache/fontconfig"];
        let readable = system.into_iter().map(PathBuf::from);
        let read = AccessFs::ReadFile | AccessFs::ReadDir;
        let rule = |file: Option<File>, access: BitFlags<AccessFs>| {
            Some(Ok::<_, RulesetError>(PathBeneath::new(file?, access)))
        };
        let rules = || {
            Ruleset::default()
                // The first that also holds against emptying a file. Without all of it there is an error.
                .set_compatibility(CompatLevel::HardRequirement)
                .handle_access(AccessFs::from_all(ABI::V3))?
                // More of the same, where the kernel has it. `calls` holds against these too.
                .set_compatibility(CompatLevel::BestEffort)
                .handle_access(AccessFs::from_all(ABI::V5))?
                .handle_access(AccessNet::from_all(ABI::V5))?
                .scope(Scope::from_all(ABI::V6))?
                .create()?
                // It leaves out what isn't there.
                .add_rules(path_beneath_rules(readable, read))?
                .add_rules(fonts.iter().filter_map(|place| rule(fonts::whole(place, &home), read)))?
                .add_rules(linked.fonts.iter().filter_map(|font| rule(fonts::font(font), AccessFs::ReadFile.into())))?
                .add_rules(
                    linked
                        .folders
                        .iter()
                        .filter_map(|names| rule(fonts::folder(names, &home), AccessFs::ReadDir.into())),
                )?
                .restrict_self()
        };
        let ruled = rules().map_err(|problem| problem.to_string())?;
        match ruled.ruleset {
            RulesetStatus::FullyEnforced | RulesetStatus::PartiallyEnforced => Ok(()),
            // No error comes with this one.
            RulesetStatus::NotEnforced => Err("this kernel doesn't enforce Landlock".into()),
        }
    }

    /// The calls that reading a PDF needs, with any arguments.
    const CALLS: &[i64] = &[
        // The pipes, fonts and libraries. What can be opened is up to `files`.
        libc::SYS_read,
        libc::SYS_readv,
        libc::SYS_pread64,
        libc::SYS_write,
        libc::SYS_writev,
        libc::SYS_openat,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_newfstatat,
        libc::SYS_statx,
        libc::SYS_statfs,
        libc::SYS_fstatfs,
        libc::SYS_faccessat,
        libc::SYS_faccessat2,
        libc::SYS_readlinkat,
        libc::SYS_getdents64,
        libc::SYS_lseek,
        libc::SYS_getcwd,
        libc::SYS_fadvise64,
        libc::SYS_ppoll,
        // Memory. `mmap` is below.
        libc::SYS_munmap,
        libc::SYS_mprotect,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_membarrier,
        // Threads. Those that make one are below.
        libc::SYS_futex,
        libc::SYS_set_robust_list,
        libc::SYS_set_tid_address,
        libc::SYS_rseq,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        libc::SYS_gettid,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_restart_syscall,
        // Its own signals.
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        // What it is and what time it is.
        libc::SYS_getpid,
        libc::SYS_getuid,
        libc::SYS_geteuid,
        libc::SYS_getgid,
        libc::SYS_getegid,
        libc::SYS_uname,
        libc::SYS_sysinfo,
        libc::SYS_getrandom,
        libc::SYS_clock_gettime,
        libc::SYS_clock_getres,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
        // Older names of some of these, which only this kind of processor has.
        #[cfg(target_arch = "x86_64")]
        libc::SYS_open,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_stat,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_lstat,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_access,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_readlink,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_poll,
    ];

    /// Lets only the calls through that reading a PDF needs. Any other fails with an error and doesn't end the process, so
    /// one that a library tries in vain costs no document.
    pub fn calls() -> Result<(), String> {
        let words = |problem: seccompiler::BackendError| problem.to_string();
        let when = |argument: u8, how: SeccompCmpOp, value: u64| {
            SeccompCondition::new(argument, SeccompCmpArgLen::Dword, how, value)
        };
        let only = |conditions: Vec<Result<SeccompCondition, _>>| {
            conditions.into_iter().collect::<Result<Vec<_>, _>>().and_then(SeccompRule::new).map_err(words)
        };
        let own = u64::from(std::process::id());
        let thread = libc::CLONE_THREAD as u64;
        // A thread of this process, and not a process or a thread in a namespace of its own.
        let apart = libc::CLONE_NEWUSER
            | libc::CLONE_NEWNS
            | libc::CLONE_NEWPID
            | libc::CLONE_NEWNET
            | libc::CLONE_NEWIPC
            | libc::CLONE_NEWUTS
            | libc::CLONE_NEWCGROUP;
        let kinds = (libc::MAP_SHARED | libc::MAP_PRIVATE) as u64;
        let nameless = libc::MAP_ANONYMOUS as u64;
        let name = |what: i32| only(vec![when(0, SeccompCmpOp::Eq, what as u64)]);
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = CALLS.iter().map(|call| (*call, Vec::new())).collect();
        rules.extend([
            (libc::SYS_clone, vec![only(vec![when(0, SeccompCmpOp::MaskedEq(thread | apart as u64), thread)])?]),
            // Memory of its own, and files, which fonts are read as. Other shared memory wouldn't count for the limit.
            (
                libc::SYS_mmap,
                vec![
                    only(vec![when(3, SeccompCmpOp::MaskedEq(kinds), libc::MAP_PRIVATE as u64)])?,
                    only(vec![when(3, SeccompCmpOp::MaskedEq(kinds | nameless), libc::MAP_SHARED as u64)])?,
                ],
            ),
            // How Rust gives up.
            (libc::SYS_tgkill, vec![only(vec![when(0, SeccompCmpOp::Eq, own)])?]),
            // Names for threads and for memory.
            (libc::SYS_prctl, vec![name(libc::PR_SET_NAME)?, name(libc::PR_SET_VMA)?]),
            // Its own limits, which can't be raised.
            (libc::SYS_prlimit64, vec![name(0)?]),
            (
                libc::SYS_fcntl,
                vec![
                    only(vec![when(1, SeccompCmpOp::Eq, libc::F_GETFD as u64)])?,
                    only(vec![when(1, SeccompCmpOp::Eq, libc::F_SETFD as u64)])?,
                    only(vec![when(1, SeccompCmpOp::Eq, libc::F_GETFL as u64)])?,
                ],
            ),
        ]);
        // The newer call for threads hides what it wants from a filter. The system's library takes the older one when it
        // hears that there is no such call. The filter below has to let it through: when both have an error for a call, that
        // of the later one counts.
        rules.insert(libc::SYS_clone3, Vec::new());
        let newer = BTreeMap::from([(libc::SYS_clone3, Vec::new())]);
        filter(newer, SeccompAction::Allow, SeccompAction::Errno(libc::ENOSYS as u32))?;
        filter(rules, SeccompAction::Errno(libc::EPERM as u32), SeccompAction::Allow)
    }

    pub fn filter(
        rules: BTreeMap<i64, Vec<SeccompRule>>,
        others: SeccompAction,
        these: SeccompAction,
    ) -> Result<(), String> {
        let arch = TargetArch::try_from(std::env::consts::ARCH).map_err(|problem| problem.to_string())?;
        let filter = SeccompFilter::new(rules, others, these, arch);
        let filter: BpfProgram = filter.and_then(TryInto::try_into).map_err(|problem| problem.to_string())?;
        seccompiler::apply_filter(&filter).map_err(|problem| problem.to_string())
    }
}
