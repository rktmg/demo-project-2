// SPDX-License-Identifier: GPL-3.0-only
//! Process discovery through `/proc` and whole-tree termination.
use rustix::process::{kill_process, kill_process_group, test_kill_process, Pid, Signal};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Refuses 0 (own group), negative values (groups, everyone) and init.
fn target(pid: i32) -> Option<Pid> {
    if pid > 1 {
        Pid::from_raw(pid)
    } else {
        None
    }
}

/// (pid, parent) of every process we may see.
fn processes() -> Vec<(i32, i32)> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return vec![];
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // The command name may contain spaces and parentheses; fields resume after the last ')'.
            let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
            let state = fields.next()?;
            let parent = fields.next()?.parse().ok()?;
            (state != "Z").then_some((pid, parent))
        })
        .collect()
}

/// All living descendants, children first.
pub fn descendants(root: i32) -> Vec<i32> {
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for (pid, parent) in processes() {
        children.entry(parent).or_default().push(pid);
    }
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if let Some(kids) = children.remove(&pid) {
            out.extend(&kids);
            stack.extend(kids);
        }
    }
    out
}

/// `root` and everything below it.
pub fn with_descendants(root: i32) -> Vec<i32> {
    let mut all = descendants(root);
    all.push(root);
    all
}

/// Name of the program, at most 15 characters. Empty if the process is gone.
pub fn name(pid: i32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .unwrap_or_default()
        .trim_end()
        .to_owned()
}

/// Fields of `/proc/<pid>/stat` from the state on.
fn stat(pid: i32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    Some(
        stat[stat.rfind(')')? + 1..]
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    )
}

pub fn parent(pid: i32) -> Option<i32> {
    stat(pid)?.get(1)?.parse().ok()
}

/// Processor time used so far, with that of children that have ended.
pub fn cpu_ticks(pids: &[i32]) -> u64 {
    let used = |pid: &i32| -> Option<u64> {
        stat(*pid)?
            .get(11..15)?
            .iter()
            .map(|t| t.parse::<u64>().ok())
            .sum()
    };
    pids.iter().filter_map(used).sum()
}

/// What Ctrl-C sends, to this one process.
pub fn interrupt(pid: i32) {
    signal(pid, Signal::INT);
}

pub fn is_alive(pid: i32) -> bool {
    let Some(p) = target(pid) else { return false };
    if !matches!(test_kill_process(p), Ok(()) | Err(rustix::io::Errno::PERM)) {
        return false;
    }
    // A zombie still accepts signals but runs nothing.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s[s.rfind(')')? + 1..]
                .split_whitespace()
                .next()
                .map(|state| state != "Z")
        })
        .unwrap_or(false)
}

fn signal(pid: i32, sig: Signal) {
    if let Some(p) = target(pid) {
        let _ = kill_process(p, sig);
    }
}

/// SIGTERM, up to `grace` to exit, then SIGKILL for whoever is left.
pub fn terminate(pids: &[i32], grace: Duration) {
    for &pid in pids.iter().rev() {
        signal(pid, Signal::TERM);
    }
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline && pids.iter().any(|&p| is_alive(p)) {
        std::thread::sleep(Duration::from_millis(20));
    }
    for &pid in pids.iter().rev().filter(|&&p| is_alive(p)) {
        signal(pid, Signal::KILL);
    }
}

/// Terminates `root`, its process group and every descendant, including re-sessioned ones.
pub fn kill_tree(root: i32, grace: Duration) {
    let mut pids = vec![root];
    pids.extend(descendants(root));
    terminate(&pids, grace);
    if let Some(p) = target(root) {
        let _ = kill_process_group(p, Signal::KILL);
    }
}

/// Processes whose executable lives below `dir`. Catches daemons that re-parented to init.
pub fn running_from(dir: &Path, except: &HashSet<i32>) -> Vec<i32> {
    // `/data/user/0/x` and `/data/data/x` are the same place; compare resolved paths.
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let me = std::process::id() as i32;
    processes()
        .into_iter()
        .map(|(pid, _)| pid)
        .filter(|pid| *pid != me && !except.contains(pid))
        .filter(|pid| exe(*pid).is_some_and(|e| e.starts_with(&dir)))
        .collect()
}

fn exe(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Processes whose root directory is `root`, i.e. everything running inside a chroot.
///
/// Compares inodes, because the text of `/proc/<pid>/root` depends on the reader's own root and
/// mount namespace. If `root` is the caller's "/", the answer is empty by design: callers kill
/// what is returned here, and that must never be the whole device.
pub fn running_in_root(root: &Path) -> Vec<i32> {
    let id = |path: &Path| std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
    let (Some(wanted), own) = (id(root), id(Path::new("/"))) else {
        return vec![];
    };
    if Some(wanted) == own {
        return vec![];
    }
    processes()
        .into_iter()
        .map(|(pid, _)| pid)
        .filter(|pid| id(Path::new(&format!("/proc/{pid}/root"))) == Some(wanted))
        .collect()
}

/// True when every name matches some visible process (first 15 bytes, like `pgrep -x`).
pub fn all_running(names: &[&str]) -> bool {
    let all: Vec<i32> = processes().into_iter().map(|(pid, _)| pid).collect();
    all_among(&all, names)
}

/// The same for some of the processes.
pub fn all_among(pids: &[i32], names: &[&str]) -> bool {
    let running: HashSet<String> = pids.iter().map(|pid| name(*pid)).collect();
    names
        .iter()
        .all(|n| running.contains(&n[..n.len().min(15)]))
}

/// Sends SIGKILL to programs installed below `dir` with one of these names. Limited to a
/// directory so that a PC with its own desktop never loses it.
pub fn kill_named_from(dir: &Path, names: &[&str]) {
    for pid in running_from(dir, &HashSet::new()) {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        // The kernel keeps 15 characters.
        if names
            .iter()
            .any(|n| n[..n.len().min(15)] == *comm.trim_end())
        {
            signal(pid, Signal::KILL);
        }
    }
}

/// Sends SIGKILL to every other process of ours whose command line contains `text`.
pub fn kill_with_argument(text: &str) {
    let own = std::process::id() as i32;
    for (pid, _) in processes() {
        if pid != own
            && std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|c| String::from_utf8_lossy(&c).contains(text))
        {
            signal(pid, Signal::KILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_processes_by_executable_location() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("dd-sleeper");
        std::fs::copy("/bin/sleep", &exe).unwrap();
        let mut child = std::process::Command::new(&exe).arg("60").spawn().unwrap();
        let pid = child.id() as i32;
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(running_from(d.path(), &HashSet::new()), vec![pid]);
        assert!(running_from(d.path(), &HashSet::from([pid])).is_empty());
        assert!(all_running(&["dd-sleeper"]) && !all_running(&["dd-sleeper", "no-such-proc"]));
        terminate(&[pid], Duration::from_secs(1));
        child.wait().unwrap();
        assert!(!is_alive(pid));
    }

    #[test]
    fn the_real_root_is_never_a_chroot() {
        assert!(running_in_root(Path::new("/")).is_empty());
        assert!(running_in_root(Path::new("/tmp/..")).is_empty());
        assert!(running_in_root(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn never_signals_init_or_everyone() {
        // pid 0 (own group), -1 (everyone) and 1 must be ignored.
        terminate(&[0, -1, 1], Duration::ZERO);
        assert!(is_alive(std::process::id() as i32));
    }

    #[test]
    fn killing_by_name_stays_inside_the_directory() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("dd-named-prog");
        std::fs::copy("/bin/sleep", &exe).unwrap();
        let mut inside = std::process::Command::new(&exe).arg("30").spawn().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        kill_named_from(elsewhere.path(), &["dd-named-prog"]);
        kill_named_from(d.path(), &["other"]);
        std::thread::sleep(Duration::from_millis(50));
        assert!(inside.try_wait().unwrap().is_none(), "still running");
        kill_named_from(d.path(), &["dd-named-prog"]);
        assert!(!inside.wait().unwrap().success());
    }
}
