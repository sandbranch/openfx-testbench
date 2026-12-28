//! Writes the results as JSON for programs and Markdown for people.

use crate::Result;
use crate::checks::{Check, PluginReport, Status};
use crate::fetch::Pinned;
use crate::recipe::{Fault, Recipe};
use serde::Serialize;
use std::fmt::Write;
use std::path::Path;
use std::process::Command;

pub struct Package {
    pub id: String,
    pub recipe: Recipe,
    /// Set if the download or the bench failed.
    pub not_tested: Option<String>,
    pub plugins: Vec<PluginReport>,
}

/// One of our own bad plug-ins, and whether the bench noticed the fault.
#[derive(Serialize)]
pub struct BadCheck {
    pub kind: &'static str,
    pub check: &'static str,
    pub expected: Status,
    pub got: Option<Status>,
    pub detail: String,
    pub noticed: bool,
}

#[derive(Serialize)]
pub struct Results<'a> {
    meaning: &'static str,
    bench_version: &'static str,
    bench_healthy: bool,
    date: String,
    os: String,
    architecture: &'static str,
    seconds: u64,
    timeout_seconds: u64,
    tools: &'a Pinned,
    bad_plugins: Vec<BadCheck>,
    packages: Vec<PackageJson>,
}

#[derive(Serialize)]
struct PackageJson {
    id: String,
    name: String,
    page: String,
    version: String,
    license: String,
    license_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    download: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    sha256: String,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_tested: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    remarks: Vec<String>,
    plugins: Vec<PluginReport>,
}

const MEANING: &str = "These results say how each plug-in behaves in two small test hosts. \
    They do not say whether it works in any editor.";

/// The table's columns: a heading and the checks behind it.
const COLUMNS: [(&str, &[&str]); 10] = [
    ("Loads", &["load", "create"]),
    ("Float", &["render_float"]),
    ("8-bit", &["render_8bit"]),
    ("Repeats", &["repeat"]),
    ("Parameter", &["parameter"]),
    ("Animation", &["animation"]),
    ("Sequence", &["sequence", "moving_footage"]),
    ("Clean, 1 frame", &["clean_one_frame"]),
    ("Clean, 5 frames", &["clean_five_frames"]),
    ("Unloads", &["unload"]),
];

fn word(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::Note => "note",
        Status::NotApplicable => "n/a",
        Status::NotRun => "not run",
        Status::Unsupported => "unsupported",
        Status::Unresolved => "unresolved",
        Status::Fail => "FAIL",
        Status::Error => "ERROR",
        Status::Hang => "HANG",
        Status::Crash => "CRASH",
    }
}

/// "5 pass, 1 CRASH", worst last.
fn tally(statuses: impl Iterator<Item = Status>) -> String {
    let mut all: Vec<Status> = statuses.collect();
    all.sort();
    let groups = all.chunk_by(|a, b| a == b).map(|g| (g.len(), word(g[0])));
    match groups.clone().count() {
        0 => "".into(),
        1 if all.len() == 1 => word(all[0]).into(),
        _ => groups
            .map(|(n, w)| format!("{n} {w}"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

impl Package {
    pub fn new(id: String, recipe: Recipe) -> Package {
        Package {
            id,
            recipe,
            not_tested: None,
            plugins: vec![],
        }
    }

    /// One plain sentence about the whole package.
    pub fn summary(&self) -> String {
        if let Some(reason) = &self.recipe.skip {
            return format!("skipped: {reason}");
        }
        if let Some(reason) = &self.not_tested {
            return format!("not tested: {reason}");
        }
        // Not a statement about the plug-in, so the reason comes first.
        let missing =
            |p: &PluginReport| p.check("load").is_some_and(|c| c.status == Status::NotRun);
        if let Some(first) = self
            .plugins
            .first()
            .filter(|_| self.plugins.iter().all(missing))
        {
            return format!("not tested: {}", first.checks[0].detail);
        }
        let count =
            |f: &dyn Fn(&PluginReport) -> bool| self.plugins.iter().filter(|p| f(p)).count();
        let total = self.plugins.len();
        let of = |n: usize| {
            if total == 1 {
                String::new()
            } else {
                format!("{n} of {total} ")
            }
        };
        let rendered = |p: &PluginReport| {
            ["render_float", "render_8bit"]
                .iter()
                .any(|c| p.check(c).is_some_and(|c| c.status <= Status::Note))
        };
        let problems = count(&|p| p.worst().is_problem());
        let mut parts = Vec::new();
        if problems > 0 {
            parts.push(format!("{}with a problem", of(problems)));
        }
        let uncovered = count(&|p| !p.worst().is_problem() && !rendered(p));
        if uncovered > 0 {
            parts.push(format!("{}not covered", of(uncovered)));
        }
        let unclear = count(&|p| {
            !p.worst().is_problem() && rendered(p) && p.checks.iter().any(Check::is_open)
        });
        if unclear > 0 {
            parts.push(format!(
                "{}passes in our test hosts, with an open question",
                of(unclear)
            ));
        }
        let good = total - problems - uncovered - unclear;
        if good > 0 {
            parts.push(format!("{}passes in our test hosts", of(good)));
        }
        // Never let a pass hide that the plug-in did nothing.
        let idle = count(&|p| rendered(p) && !p.effect_seen);
        if idle > 0 {
            parts.push(format!("{}never seen to change a picture", of(idle)));
        }
        // Nor a check that did not happen.
        for name in [
            "parameter",
            "sequence",
            "animation",
            "moving_footage",
            "clean_one_frame",
            "clean_five_frames",
        ] {
            let missing = count(&|p| {
                rendered(p) && p.check(name).is_some_and(|c| c.status == Status::NotRun)
            });
            if missing > 0 {
                parts.push(format!(
                    "{}{} not checked",
                    of(missing),
                    name.replace('_', " ")
                ));
            }
        }
        parts.join("; ").replace("with a problem", "has a problem")
    }
}

impl<'a> Results<'a> {
    pub fn new(
        tools: &'a Pinned,
        bench_healthy: bool,
        seconds: u64,
        timeout_seconds: u64,
        bad_plugins: Vec<BadCheck>,
        packages: Vec<Package>,
    ) -> Result<Results<'a>> {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let name = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="));
        let date = Command::new("date").args(["--utc", "+%Y-%m-%d"]).output()?;
        let packages = packages.into_iter().map(|p| PackageJson {
            summary: p.summary(),
            id: p.id,
            name: p.recipe.name,
            page: p.recipe.page,
            version: p.recipe.version,
            license: p.recipe.license,
            license_url: p.recipe.license_url,
            download: p.recipe.url,
            sha256: p.recipe.sha256,
            skipped: p.recipe.skip,
            not_tested: p.not_tested,
            remarks: p.recipe.remarks,
            plugins: p.plugins,
        });
        Ok(Results {
            meaning: MEANING,
            bench_version: env!("CARGO_PKG_VERSION"),
            bench_healthy,
            date: String::from_utf8_lossy(&date.stdout).trim().into(),
            os: name.unwrap_or("Linux").trim_matches('"').into(),
            architecture: std::env::consts::ARCH,
            seconds,
            timeout_seconds,
            tools,
            bad_plugins,
            packages: packages.collect(),
        })
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(
            dir.join("results.json"),
            serde_json::to_string_pretty(self)? + "\n",
        )?;
        std::fs::write(dir.join("RESULTS.md"), self.markdown()?)?;
        Ok(())
    }

    fn markdown(&self) -> Result<String> {
        let mut md = String::new();
        writeln!(md, "# OpenFX plug-in results\n")?;
        writeln!(md, "{MEANING}\n")?;
        if !self.bench_healthy {
            writeln!(
                md,
                "**The bench did not pass its own checks. Do not rely on this page.**\n"
            )?;
        }
        writeln!(
            md,
            "Made by openfx-testbench {} on {}, {} {}, without a graphics card. Hosts: ofxtesthost {} and ofxprobe {}. \
             This file is generated; the README explains the words.\n",
            self.bench_version,
            self.date,
            self.os,
            self.architecture,
            self.tools.test_kit.version,
            self.tools.probe.version,
        )?;
        writeln!(md, "## Overview\n")?;
        writeln!(md, "| Package | Version | Result |\n|---|---|---|")?;
        for p in &self.packages {
            writeln!(
                md,
                "| [{}]({}) | {} | {} |",
                p.name,
                p.page,
                p.version,
                cell(&p.summary)
            )?;
        }

        writeln!(md, "\n## Checks\n")?;
        writeln!(
            md,
            "Packages with several plug-ins show how many got each result.\n"
        )?;
        let headings: Vec<_> = COLUMNS.iter().map(|(heading, _)| *heading).collect();
        writeln!(md, "| Package | {} |", headings.join(" | "))?;
        writeln!(md, "|---{}|", "|---".repeat(COLUMNS.len()))?;
        for p in self.packages.iter().filter(|p| !p.plugins.is_empty()) {
            let cells = COLUMNS.map(|(_, checks)| {
                // Where one of two checks does not apply, the other one counts.
                let worst = |plugin: &PluginReport| {
                    let all = || checks.iter().filter_map(|c| Some(plugin.check(c)?.status));
                    all()
                        .filter(|s| *s != Status::NotApplicable)
                        .max()
                        .or(all().max())
                };
                tally(p.plugins.iter().filter_map(worst))
            });
            writeln!(md, "| {} | {} |", p.name, cells.join(" | "))?;
        }

        writeln!(md, "\n## Problems, open questions and remarks\n")?;
        for p in &self.packages {
            for plugin in &p.plugins {
                let name = if plugin.id.is_empty() {
                    &plugin.bundle
                } else {
                    &plugin.id
                };
                let odd = |c: &&Check| c.status >= Status::Unresolved || c.finding.is_some();
                for check in plugin.checks.iter().filter(odd) {
                    let (label, state) = (check.name.replace('_', " "), word(check.status));
                    let detail = &check.detail;
                    writeln!(
                        md,
                        "- **{}** (`{name}`), {label}: {state}. {detail}",
                        p.name
                    )?;
                    let (fault, text) = match &check.finding {
                        Some(f) => (f.fault, f.text.as_str()),
                        None => (Fault::Unresolved, "Nobody has looked into it yet."),
                    };
                    let cause = match fault {
                        Fault::PlugIn => "in the plug-in",
                        Fault::Host => "in the test host",
                        Fault::Expected => "none, this is expected",
                        Fault::Unresolved => "not known",
                    };
                    writeln!(md, "  - Cause: {cause}. {text}")?;
                }
            }
            for remark in &p.remarks {
                writeln!(md, "- **{}**, remark: {remark}", p.name)?;
            }
        }

        writeln!(md, "\n## Downloads\n")?;
        writeln!(
            md,
            "| Package | License | File | SHA-256 |\n|---|---|---|---|"
        )?;
        for p in self.packages.iter().filter(|p| !p.download.is_empty()) {
            let file = p.download.rsplit('/').next().unwrap_or("");
            writeln!(
                md,
                "| {} | [{}]({}) | [{file}]({}) | `{}` |",
                p.name, p.license, p.license_url, p.download, p.sha256
            )?;
        }

        writeln!(md, "\n## The bench's check of itself\n")?;
        writeln!(
            md,
            "Our own plug-ins, each broken in one way. The bench must notice every one.\n"
        )?;
        writeln!(
            md,
            "| Plug-in | Check | Expected | Got | Noticed |\n|---|---|---|---|---|"
        )?;
        for b in &self.bad_plugins {
            let got = b.got.map_or("nothing", word);
            let noticed = if b.noticed { "yes" } else { "**NO**" };
            writeln!(
                md,
                "| {} | {} | {} | {got} | {noticed} |",
                b.kind,
                b.check,
                word(b.expected)
            )?;
        }
        Ok(md)
    }
}

/// Text that is safe inside one table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}
