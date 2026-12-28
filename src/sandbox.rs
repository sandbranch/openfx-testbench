//! Runs one program inside bubblewrap: no network, no home folder, nothing
//! writable except private folders in memory and one output folder.

use crate::Result;
use std::fs::File;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Job<'a> {
    /// Folders the program may read: (real folder, path inside the sandbox).
    pub read: Vec<(&'a Path, String)>,
    /// The one real folder it may write, seen as /out. Its logs go here too.
    pub out: &'a Path,
    pub argv: Vec<String>,
    pub timeout: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Exit(i32),
    Signal(i32),
    Timeout,
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub end: End,
    pub stdout: String,
    pub stderr: String,
    pub seconds: f64,
}

/// Limits for each process: 16 GiB of address space, and 256 MiB for one file.
/// There is no limit on all processes together or on how many there are, so a
/// hostile plug-in could still use up this computer's memory.
const MEMORY: &str = "--as=17179869184";
const FILE_SIZE: &str = "--fsize=268435456";
/// For each folder that lives in memory: 1 GiB.
const FOLDER_SIZE: &str = "1073741824";

pub fn run(job: &Job) -> Result<Outcome> {
    let mut cmd = Command::new("bwrap");
    cmd.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
    ])
    .args(["--uid", "1000", "--gid", "1000", "--hostname", "testbench"])
    .args(["--setenv", "PATH", "/usr/bin", "--setenv", "HOME", "/tmp"])
    .args(["--setenv", "LANG", "C.UTF-8"])
    // Without this, threads of GNU OpenMP use the processor while they wait.
    // LibreNoise 0.2.1, three at a time on a busy 24-thread computer, took
    // about 1.4 seconds for five small frames without it, and 0.25 with it.
    .args(["--setenv", "OMP_WAIT_POLICY", "passive"])
    .args(["--ro-bind", "/usr", "/usr"]);
    for dir in ["/bin", "/lib", "/lib64"] {
        match std::fs::read_link(dir) {
            Ok(target) => cmd.arg("--symlink").arg(target).arg(dir),
            Err(_) => cmd.args(["--ro-bind-try", dir, dir]),
        };
    }
    for path in ["/etc/ld.so.cache", "/etc/alternatives", "/etc/fonts"] {
        cmd.args(["--ro-bind-try", path, path]);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev"]);
    for dir in ["/tmp", "/dev/shm"] {
        cmd.args(["--size", FOLDER_SIZE, "--tmpfs", dir]);
    }
    for (real, inside) in &job.read {
        cmd.arg("--ro-bind").arg(real).arg(inside);
    }
    cmd.arg("--bind")
        .arg(job.out)
        .arg("/out")
        // These two are folders in memory without a size of their own.
        .args(["--remount-ro", "/dev", "--remount-ro", "/"])
        .args(["--chdir", "/out", "--"]);
    cmd.args(["/usr/bin/prlimit", "--core=0", MEMORY, FILE_SIZE])
        .args(&job.argv);

    // The logs are kept outside /out, where the program could replace them.
    let log = |kind: &str| beside(job.out, kind);
    let start = Instant::now();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(File::create(log("stdout"))?)
        .stderr(File::create(log("stderr"))?)
        .spawn()
        .map_err(|e| format!("cannot start bwrap (bubblewrap): {e}"))?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if start.elapsed() > job.timeout {
            // bwrap is the parent of everything inside, and --die-with-parent
            // takes the whole sandbox down with it.
            child.kill()?;
            child.wait()?;
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let read = |kind: &str| -> Result<String> {
        let mut bytes = Vec::new();
        File::open(log(kind))?
            .take(16 << 20)
            .read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let (stdout, stderr) = (read("stdout")?, read("stderr")?);
    let end = match status {
        None => End::Timeout,
        Some(s) => match s.code() {
            // bwrap reports a program killed by a signal as 128 + the signal.
            Some(code) if code > 128 => End::Signal(code - 128),
            Some(code) => End::Exit(code),
            None => End::Signal(s.signal().unwrap_or(0)),
        },
    };
    if end == End::Exit(1) && stderr.starts_with("bwrap: ") {
        return Err(format!("the sandbox did not start: {}", stderr.trim()).into());
    }
    Ok(Outcome {
        end,
        stdout,
        stderr,
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// Proves that the sandbox works on this machine before any plug-in runs: the
/// home folder must be out of sight and the only network device must be "lo".
pub fn verify(work: &Path) -> Result<()> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home".into());
    let out = work.join("sandbox-check");
    std::fs::create_dir_all(&out)?;
    let script = r#"for d in "$1" /home /root; do test -e "$d" && echo "sees $d"; done
        tail -n +3 /proc/net/dev | grep -v '^ *lo:' && echo "sees a network"
        for d in / /usr /dev; do
            touch "$d/openfx-testbench" 2>/dev/null && echo "can write to $d"
        done
        echo done"#;
    let argv = ["/bin/sh", "-c", script, "sh", &home]
        .map(String::from)
        .to_vec();
    let seen = run(&Job {
        read: vec![],
        out: &out,
        argv,
        timeout: Duration::from_secs(20),
    })?;
    if seen.end != End::Exit(0) || seen.stdout.trim() != "done" {
        return Err(format!(
            "the sandbox is not tight on this machine, so no plug-in was run: {} {}",
            seen.stdout.trim(),
            seen.stderr.trim()
        )
        .into());
    }
    Ok(())
}

/// The path "FOLDER.ENDING" next to a folder.
pub fn beside(folder: &Path, ending: &str) -> PathBuf {
    let mut name = folder.as_os_str().to_owned();
    name.push(".");
    name.push(ending);
    name.into()
}
