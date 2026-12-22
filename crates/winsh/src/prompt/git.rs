use crate::{Shell, exec};
use std::{
    fmt::Write as _,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

const STATUS_BUDGET: Duration = Duration::from_millis(100);
const RETRY_AFTER: Duration = Duration::from_secs(10);

// Prompt substitutions run in temporary subshells. Share one outstanding
// scan and its retry timer across those copies, independently for each tab.
#[derive(Clone, Default)]
pub(crate) struct StatusProbe(Arc<Mutex<ProbeState>>);

#[derive(Default)]
struct ProbeState {
    pending: Option<mpsc::Receiver<Option<Info>>>,
    slow: Option<(PathBuf, Instant)>,
}

#[derive(Debug)]
struct Slow;

impl StatusProbe {
    fn run(
        &self,
        dir: &Path,
        budget: Duration,
        scan: impl FnOnce() -> Option<Info> + Send + 'static,
    ) -> Result<Option<Info>, Slow> {
        let mut state = self.0.try_lock().map_err(|_| Slow)?;
        if let Some(pending) = &state.pending {
            if matches!(pending.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return Err(Slow);
            }
            // A late result may predate a commit, checkout or directory change.
            state.pending = None;
        }
        if let Some((repo, when)) = &state.slow
            && repo == dir
            && when.elapsed() < RETRY_AFTER
        {
            return Err(Slow);
        }
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(scan());
            })
            .map_err(|_| Slow)?;
        match rx.recv_timeout(budget) {
            Ok(info) => Ok(info),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                state.pending = Some(rx);
                state.slow = Some((dir.to_owned(), Instant::now()));
                Err(Slow)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
}

#[derive(Default)]
pub(super) struct Info {
    pub branch: String,
    pub changes: String,
    pub tracking: String,
}

pub(super) fn info(shell: &Shell) -> Info {
    let Some(dir) = git_dir(shell) else {
        return Info::default();
    };
    let snapshot = shell.clone();
    match shell
        .prompt_git
        .run(&dir, STATUS_BUDGET, move || status(&snapshot))
    {
        Ok(Some(info)) => info,
        result => Info {
            branch: read_head(&dir).unwrap_or_default(),
            tracking: if result.is_err() {
                " …".into()
            } else {
                String::new()
            },
            ..Info::default()
        },
    }
}

fn git_dir(shell: &Shell) -> Option<PathBuf> {
    if let Some(dir) = shell.var("GIT_DIR").filter(|v| !v.is_empty()) {
        return Some(shell.cwd().join(dir));
    }
    shell.cwd().ancestors().find_map(|parent| {
        let dotgit = parent.join(".git");
        if dotgit.exists() {
            Some(dotgit)
        } else if parent.join("HEAD").is_file() && parent.join("objects").is_dir() {
            Some(parent.to_owned()) // Bare repository.
        } else {
            None
        }
    })
}

fn status(shell: &Shell) -> Option<Info> {
    let mut git = Command::new(exec::resolve(shell, "git".as_ref()).ok()?);
    git.current_dir(shell.cwd())
        .env_clear()
        .envs(shell.environment().iter().map(|(key, value)| (key, value)))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = shell.var("GIT_DIR").filter(|v| !v.is_empty()) {
        git.env("GIT_DIR", dir);
    }
    let output = git
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--ahead-behind",
            "--untracked-files=normal",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_status(&output.stdout))
}

fn parse_status(output: &[u8]) -> Info {
    let mut info = Info::default();
    let (mut staged, mut unstaged, mut untracked, mut conflicts) = (0usize, 0usize, 0usize, 0usize);
    let mut oid = "";
    let mut records = output.split(|&b| b == 0);
    while let Some(record) = records.next() {
        match record {
            [kind @ (b'1' | b'2'), b' ', x, y, b' ', ..] => {
                staged += usize::from(*x != b'.');
                unstaged += usize::from(*y != b'.');
                if *kind == b'2' {
                    // A rename or copy has a second NUL-delimited path.
                    records.next();
                }
            }
            [b'u', b' ', ..] => conflicts += 1,
            [b'?', b' ', ..] => untracked += 1,
            _ => {
                if let Some(name) = record.strip_prefix(b"# branch.head ") {
                    info.branch = String::from_utf8_lossy(name).into_owned();
                } else if let Some(hash) = record.strip_prefix(b"# branch.oid ") {
                    oid = std::str::from_utf8(hash).unwrap_or_default();
                } else if let Some(counts) = record.strip_prefix(b"# branch.ab ") {
                    let counts = std::str::from_utf8(counts).unwrap_or_default();
                    if let Some((ahead, behind)) =
                        counts.strip_prefix('+').and_then(|s| s.split_once(" -"))
                    {
                        append_count(&mut info.tracking, '↑', ahead.parse().unwrap_or(0));
                        append_count(&mut info.tracking, '↓', behind.parse().unwrap_or(0));
                    }
                }
            }
        }
    }
    if info.branch == "(detached)" {
        info.branch = oid.chars().take(8).collect();
    }
    for (marker, count) in [
        ('+', staged),
        ('!', unstaged),
        ('?', untracked),
        ('~', conflicts),
    ] {
        append_count(&mut info.changes, marker, count);
    }
    info
}

fn append_count(text: &mut String, marker: char, count: usize) {
    if count > 0 {
        write!(text, " {marker}{count}").unwrap();
    }
}

// Keep the branch visible in bare repositories and when Git is unavailable.
fn read_head(dir: &Path) -> Option<String> {
    let dir = if dir.is_file() {
        let pointer = read_git_line(dir)?;
        dir.parent()?.join(pointer.strip_prefix("gitdir: ")?)
    } else {
        dir.to_owned()
    };
    let head = read_git_line(&dir.join("HEAD"))?;
    if let Some(branch) = head.strip_prefix("ref: refs/heads/") {
        return Some(branch.to_owned());
    }
    (matches!(head.len(), 40 | 64) && head.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| head[..8].to_owned())
}

fn read_git_line(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let mut line = String::new();
    fs::File::open(path)
        .ok()?
        .take(8193)
        .read_to_string(&mut line)
        .ok()?;
    if line.len() > 8192 {
        return None;
    }
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_scan_does_not_queue_more_work_or_publish_stale_counts() {
        let probe = StatusProbe::default();
        let repo = Path::new("repo");
        let other = Path::new("other");
        let (release, wait) = mpsc::channel();
        assert!(
            probe
                .clone()
                .run(repo, Duration::ZERO, move || {
                    wait.recv_timeout(Duration::from_secs(5)).unwrap();
                    Some(Info {
                        changes: " !1".into(),
                        ..Info::default()
                    })
                })
                .is_err()
        );
        assert!(probe.run(other, STATUS_BUDGET, || None).is_err());
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(info) = probe.run(other, Duration::from_secs(1), || None) {
                assert!(info.is_none());
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert!(probe.run(repo, STATUS_BUDGET, || None).is_err());
        probe.0.lock().unwrap().slow.as_mut().unwrap().1 -= RETRY_AFTER;
        assert!(
            probe
                .run(repo, Duration::from_secs(1), || None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn porcelain_records_handle_renames_conflicts_and_upstream_counts() {
        let info = parse_status(
            b"# branch.oid abcdef0123456789\0# branch.head (detached)\0# branch.ab +3 -2\0\
              2 RM N... 100644 100644 100644 a b R100 new\0? old name\0\
              u UU N... 100644 100644 100644 100644 a b c conflict\0? untracked\xff\0! ignored\0",
        );
        assert_eq!(info.branch, "abcdef01");
        assert_eq!(info.changes, " +1 !1 ?1 ~1");
        assert_eq!(info.tracking, " ↑3 ↓2");
    }
}
