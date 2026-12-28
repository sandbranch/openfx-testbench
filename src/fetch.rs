//! Downloads, checks, unpacks and builds everything the bench runs. All of it
//! goes under work/, which git ignores.

use crate::Result;
use crate::hosts::{FRAME, Tools, probe_batch};
use crate::picture;
use crate::recipe::Recipe;
use crate::sandbox::{self, End, Job};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pinned {
    pub test_kit: Download,
    pub sdk: Download,
    pub probe: Commit,
    pub probe_openfx: Commit,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub version: String,
    pub license: String,
    pub url: String,
    pub file: String,
    pub sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub version: String,
    pub license: String,
    pub repository: String,
    pub commit: String,
}

pub fn sha256(path: &Path) -> Result<String> {
    let digest = Sha256::digest(std::fs::read(path)?);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads a file unless a copy with the right checksum is already there.
fn download(url: &str, name: &str, expected: &str, work: &Path) -> Result<PathBuf> {
    let dir = work.join("downloads");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}-{name}", &expected[..12]));
    if path.is_file() && sha256(&path)? == expected {
        return Ok(path);
    }
    let part = path.with_extension("part");
    let status = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--retry",
            "2",
        ])
        .args([
            "--proto",
            "=https",
            "--max-time",
            "300",
            "--max-filesize",
            "500000000",
        ])
        .arg("--output")
        .arg(&part)
        .arg("--")
        .arg(url)
        .status()
        .map_err(|e| format!("cannot start curl: {e}"))?;
    if !status.success() {
        return Err(format!("download failed: {url}").into());
    }
    let actual = sha256(&part)?;
    if actual != expected {
        return Err(format!(
            "{url} is not the file the recipe describes: its sha256 is {actual}, not {expected}"
        )
        .into());
    }
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// Unpacks an archive inside the sandbox, into a new empty folder.
fn unpack(archive: &Path, to: &Path) -> Result<()> {
    let done = sandbox::beside(to, "done");
    if done.is_file() {
        return Ok(());
    }
    if to.exists() {
        std::fs::remove_dir_all(to)?;
    }
    std::fs::create_dir_all(to)?;
    let name = archive.to_string_lossy();
    let argv: &[&str] = if name.ends_with(".zip") {
        &["/usr/bin/unzip", "-q", "/archive", "-d", "/out"]
    } else {
        &[
            "/usr/bin/tar",
            "--extract",
            "--gzip",
            "--no-same-owner",
            "--file=/archive",
            "--directory=/out",
        ]
    };
    let outcome = sandbox::run(&Job {
        read: vec![(archive, "/archive".into())],
        out: to,
        argv: argv.iter().map(|s| s.to_string()).collect(),
        timeout: Duration::from_secs(120),
    })?;
    if outcome.end != End::Exit(0) {
        return Err(format!("cannot unpack {name}: {}", outcome.stderr.trim()).into());
    }
    std::fs::write(done, "")?;
    Ok(())
}

/// Every real file below a folder. Links are left out, so an archive cannot
/// lead the bench to files elsewhere.
fn files_below(dir: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            files_below(&entry.path(), found)?;
        } else if entry.file_type()?.is_file() {
            found.push(entry.path());
        }
    }
    Ok(())
}

pub struct Bundle {
    pub path: PathBuf,
    pub binary_sha256: String,
}

/// Downloads a recipe's archive and returns the bundles to test.
pub fn plugin(id: &str, recipe: &Recipe, work: &Path) -> Result<Vec<Bundle>> {
    let name = recipe.url.rsplit('/').next().unwrap_or("archive");
    let archive = download(&recipe.url, name, &recipe.sha256, work)?;
    let dir = work
        .join("plugins")
        .join(format!("{id}-{}", &recipe.sha256[..12]));
    unpack(&archive, &dir)?;
    let mut files = Vec::new();
    files_below(&dir, &mut files)?;
    for expected in &recipe.expected_files {
        if !files.iter().any(|f| f.ends_with(expected)) {
            return Err(format!("{expected} is not in the download").into());
        }
    }
    let mut bundles = Vec::new();
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "ofx"))
    {
        // NAME.ofx.bundle/Contents/Linux-x86-64/NAME.ofx
        let mut parents = file.ancestors().skip(1);
        if parents
            .next()
            .is_none_or(|p| !p.ends_with("Contents/Linux-x86-64"))
        {
            continue;
        }
        let Some(path) = parents.nth(1) else { continue };
        bundles.push(Bundle {
            path: path.into(),
            binary_sha256: sha256(file)?,
        });
    }
    bundles.sort_by(|a, b| a.path.cmp(&b.path));
    if bundles.len() != recipe.bundles {
        let (n, wanted) = (bundles.len(), recipe.bundles);
        return Err(
            format!("the download holds {n} Linux bundles, the recipe says {wanted}").into(),
        );
    }
    if !recipe.only.is_empty() {
        bundles.retain(|b| recipe.only.iter().any(|name| b.path.ends_with(name)));
        if bundles.len() != recipe.only.len() {
            return Err("a bundle named in `only` is not in the download".into());
        }
    }
    Ok(bundles)
}

fn tool(command: &mut Command) -> Result<()> {
    let output = command
        .output()
        .map_err(|e| format!("cannot start {command:?}: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{command:?} failed:\n{}", error.trim()).into());
    }
    Ok(())
}

/// Fetches exactly one git commit.
fn checkout(source: &Commit, dir: &Path) -> Result<()> {
    let git = || {
        let mut git = Command::new("git");
        git.arg("-C").arg(dir).env("GIT_TERMINAL_PROMPT", "0");
        git
    };
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)?;
    tool(git().args(["init", "--quiet"]))?;
    tool(git().args([
        "fetch",
        "--quiet",
        "--depth",
        "1",
        &source.repository,
        &source.commit,
    ]))?;
    tool(git().args(["checkout", "--quiet", &source.commit]))
}

/// Compiles ofxprobe from its pinned source. Only the command-line host is
/// built, not the Resolume parts of that project.
fn build_probe(pinned: &Pinned, work: &Path, jobs: usize) -> Result<PathBuf> {
    let out = work
        .join("tools")
        .join(format!("ofxprobe-{}", &pinned.probe.commit[..12]));
    if out.join("ofxprobe").is_file() {
        return Ok(out);
    }
    println!("building ofxprobe, the second host (once)");
    let (source, openfx) = (work.join("src/ofxprobe"), work.join("src/openfx"));
    checkout(&pinned.probe, &source)?;
    checkout(&pinned.probe_openfx, &openfx)?;
    let mut sources = vec![source.join("source/probe/main.cpp")];
    for dir in [
        openfx.join("HostSupport/src"),
        source.join("source/ofxbridge"),
    ] {
        for entry in std::fs::read_dir(dir)? {
            sources.push(entry?.path());
        }
    }
    sources.retain(|s| s.extension().is_some_and(|e| e == "cpp"));
    sources.sort();
    let objects = work.join("src/ofxprobe-objects");
    std::fs::create_dir_all(&objects)?;
    let compiler = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    let compile = |cpp: &PathBuf| -> Result<PathBuf> {
        let object = objects
            .join(cpp.file_name().unwrap_or_default())
            .with_extension("o");
        tool(
            Command::new(&compiler)
                .args(["-std=c++17", "-O2", "-w", "-c"])
                .args(["-DOFX_SUPPORTS_MULTITHREAD", "-DOFX_SUPPORTS_OPENGLRENDER"])
                .arg("-I")
                .arg(openfx.join("include"))
                .arg("-I")
                .arg(openfx.join("HostSupport/include"))
                .arg("-I")
                .arg(source.join("source/ofxbridge"))
                .arg(cpp)
                .arg("-o")
                .arg(&object),
        )
        .map_err(|e| {
            format!("{e}\n(ofxprobe needs the expat headers: libexpat1-dev on Debian and Ubuntu)")
        })?;
        Ok(object)
    };
    let objects = crate::in_parallel(&sources, jobs, compile)
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    std::fs::create_dir_all(&out)?;
    let part = out.join("ofxprobe.part");
    tool(
        Command::new(&compiler)
            .args(objects)
            .arg("-o")
            .arg(&part)
            .args(["-lexpat", "-ldl", "-lpthread"]),
    )?;
    std::fs::rename(part, out.join("ofxprobe"))?;
    Ok(out)
}

/// Gets both hosts ready and writes the test footage.
pub fn tools(pinned: &Pinned, work: &Path, jobs: usize) -> Result<Tools> {
    let kit = &pinned.test_kit;
    let archive = download(&kit.url, &kit.file, &kit.sha256, work)?;
    let dir = work
        .join("tools")
        .join(format!("test-kit-{}", &kit.sha256[..12]));
    unpack(&archive, &dir)?;
    let probe = build_probe(pinned, work, jobs)?;

    let pictures = work.join("pictures");
    std::fs::create_dir_all(&pictures)?;
    for frame in 0..12 {
        // Two shots, and a third that cuts from the second to the first.
        for (variant, letter) in [(0, 'a'), (1, 'b'), (u32::from(frame < 2), 'c')] {
            let path = pictures.join(format!("{letter}{frame:04}.ppm"));
            std::fs::write(path, picture::footage(frame, variant))?;
        }
    }
    let last = FRAME + 4;
    std::fs::write(
        pictures.join(format!("batch-{FRAME}-{last}.txt")),
        probe_batch(FRAME..=last),
    )?;

    let runs = work.join("runs");
    if runs.exists() {
        std::fs::remove_dir_all(&runs)?;
    }
    std::fs::create_dir_all(&runs)?;
    Ok(Tools {
        test_kit: dir.join("openfx-test-kit-linux-x86_64"),
        probe,
        pictures,
        runs,
    })
}

/// Compiles one of our own bad plug-ins and returns its bundle.
pub fn build_bad(kind: &str, pinned: &Pinned, root: &Path, work: &Path) -> Result<PathBuf> {
    let sdk = &pinned.sdk;
    let archive = download(&sdk.url, &sdk.file, &sdk.sha256, work)?;
    let include = work
        .join("tools")
        .join(format!("openfx-sdk-{}", &sdk.sha256[..12]));
    unpack(&archive, &include)?;
    let bundle = work.join("bad").join(format!("{kind}.ofx.bundle"));
    let dir = bundle.join("Contents/Linux-x86-64");
    std::fs::create_dir_all(&dir)?;
    tool(
        Command::new(std::env::var("CC").unwrap_or_else(|_| "cc".into()))
            .args(["-std=gnu11", "-O1", "-Wall", "-Werror", "-shared", "-fPIC"])
            .arg(format!("-DKIND={kind}"))
            .arg("-I")
            .arg(include.join("OpenFX/include/openfx"))
            .arg(root.join("bad-plugins/bad.c"))
            .arg("-o")
            .arg(dir.join(format!("{kind}.ofx"))),
    )?;
    Ok(bundle)
}
