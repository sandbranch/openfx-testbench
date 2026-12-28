//! openfx-testbench: checks OpenFX plug-ins on Linux in a sandbox.

mod checks;
mod fetch;
mod hosts;
mod picture;
mod recipe;
mod report;
mod sandbox;

use checks::{PluginReport, Status};
use fetch::Pinned;
use hosts::{Bench, Tools};
use recipe::Recipe;
use report::{BadCheck, Package, Results};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const USAGE: &str = "\
usage: openfx-testbench run [--jobs N] [--timeout SECONDS] [NAME...]
       openfx-testbench self-check [--jobs N]
       openfx-testbench list

run         Tests every plug-in in recipes/ and writes results/results.json and
            results/RESULTS.md. With names, tests only those and writes to
            work/partial/ instead.
self-check  Only proves that the bench notices our own bad plug-ins.
list        Shows the recipes.

--jobs      How many plug-ins to test at once (default: 4, or fewer on a small
            computer).
--timeout   Seconds one step of a plug-in may take before it counts as hanging
            (default: 20).";

/// Runs `work` over all items on a few threads and keeps the order.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                while let Some((n, item)) = Some(next.fetch_add(1, Ordering::Relaxed))
                    .and_then(|n| Some((n, items.get(n)?)))
                {
                    let result = work(item);
                    done.lock().expect("a worker panicked").push((n, result));
                }
            });
        }
    });
    let mut done = done.into_inner().expect("a worker panicked");
    done.sort_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, result)| result).collect()
}

struct Options {
    command: String,
    jobs: usize,
    timeout: u64,
    names: Vec<String>,
}

fn options() -> Result<Options> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut options = Options {
        command: String::new(),
        jobs: cores.min(4),
        timeout: 20,
        names: vec![],
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut number = || -> Result<u64> {
            let n = args.next().and_then(|v| v.parse().ok()).filter(|&n| n > 0);
            n.ok_or_else(|| format!("{arg} needs a number above 0").into())
        };
        match arg.as_str() {
            "--jobs" => options.jobs = number()? as usize,
            "--timeout" => options.timeout = number()?,
            _ if arg.starts_with('-') => {
                return Err(format!("unknown option {arg}\n{USAGE}").into());
            }
            _ if options.command.is_empty() => options.command = arg,
            _ => options.names.push(arg),
        }
    }
    Ok(options)
}

/// Our bad plug-ins: the check that must notice each one, and how.
const BAD: [(&str, &str, Status); 15] = [
    ("GOOD", "parameter", Status::Pass),
    ("CRASH_LOAD", "load", Status::Crash),
    ("CRASH_RENDER", "render_float", Status::Crash),
    ("HANG", "render_float", Status::Hang),
    ("RETURN_ERROR", "render_float", Status::Error),
    ("OVERRUN", "render_float", Status::Fail),
    ("EMPTY", "render_float", Status::Fail),
    ("NOT_A_NUMBER", "render_float", Status::Fail),
    ("SMALL_AREA", "render_float", Status::Note),
    ("EARLY_EXIT", "render_float", Status::Error),
    ("CRASH_UNLOAD", "unload", Status::Crash),
    ("CRASH_UNLOAD_LATE", "unload", Status::Crash),
    ("CRASH_REPEAT", "repeat", Status::Crash),
    ("UNSTABLE", "repeat", Status::Note),
    ("DEAF", "parameter", Status::Unresolved),
];

fn self_check(
    root: &Path,
    work: &Path,
    pinned: &Pinned,
    tools: &Tools,
    jobs: usize,
) -> Result<Vec<BadCheck>> {
    println!("checking that the bench notices our own bad plug-ins");
    let recipe = Recipe::parse(
        "name = 'bad'\npage = ''\nlicense = ''\nlicense_url = ''\nversion = ''\nskip = 'local'",
    )?;
    let one = |(kind, check, expected): &(&'static str, &'static str, Status)| -> Result<BadCheck> {
        let bundle = fetch::build_bad(kind, pinned, root, work)?;
        let bench = Bench {
            tools,
            bundle: &bundle,
            label: format!("bad-{kind}"),
            timeout: Duration::from_secs(2),
            counter: AtomicUsize::new(0),
        };
        let reports = checks::test_bundle(&bench, &recipe)?;
        let found = reports.first().and_then(|r| r.check(check));
        // The control must have no problem anywhere, not only in one check.
        let clean = *kind != "GOOD" || reports.iter().all(|r| r.worst() < Status::Unresolved);
        Ok(BadCheck {
            kind,
            check,
            expected: *expected,
            got: found.map(|c| c.status),
            detail: found.map(|c| c.detail.clone()).unwrap_or_default(),
            noticed: clean && found.is_some_and(|c| c.status == *expected),
        })
    };
    // The first one also unpacks the headers, so it goes before the others.
    let mut results = vec![one(&BAD[0])?];
    results.extend(
        in_parallel(&BAD[1..], jobs, one)
            .into_iter()
            .collect::<Result<Vec<_>>>()?,
    );
    for bad in results.iter().filter(|b| !b.noticed) {
        println!(
            "  NOT NOTICED: {} (expected {:?} in {}, got {:?})",
            bad.kind, bad.expected, bad.check, bad.got
        );
    }
    Ok(results)
}

fn test_packages(
    recipes: Vec<(String, Recipe)>,
    work: &Path,
    tools: &Tools,
    options: &Options,
) -> Vec<Package> {
    let mut packages: Vec<Package> = recipes
        .into_iter()
        .map(|(id, recipe)| Package::new(id, recipe))
        .collect();
    let fetched = in_parallel(&packages, options.jobs, |p| match p.recipe.skip {
        Some(_) => Ok(vec![]),
        None => fetch::plugin(&p.id, &p.recipe, work),
    });
    let mut bundles = Vec::new();
    for (n, result) in fetched.into_iter().enumerate() {
        match result {
            Ok(found) => bundles.extend(found.into_iter().map(|b| (n, b))),
            Err(error) => {
                println!("  {}: {error}", packages[n].id);
                packages[n].not_tested = Some(error.to_string());
            }
        }
    }
    println!(
        "testing {} bundles, {} at a time",
        bundles.len(),
        options.jobs
    );
    let tested = in_parallel(
        &bundles,
        options.jobs,
        |(n, bundle)| -> Result<Vec<PluginReport>> {
            let package = &packages[*n];
            let name = bundle
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let bench = Bench {
                tools,
                bundle: &bundle.path,
                label: format!("{}-{name}", package.id),
                timeout: Duration::from_secs(package.recipe.timeout.unwrap_or(options.timeout)),
                counter: AtomicUsize::new(0),
            };
            let mut reports = checks::test_bundle(&bench, &package.recipe)?;
            for report in &mut reports {
                report.bundle = name.clone();
                report.binary_sha256 = bundle.binary_sha256.clone();
            }
            Ok(reports)
        },
    );
    for ((n, _), result) in bundles.iter().zip(tested) {
        match result {
            Ok(reports) => packages[*n].plugins.extend(reports),
            Err(error) => packages[*n].not_tested = Some(format!("the bench failed: {error}")),
        }
    }
    packages
}

fn run() -> Result<bool> {
    let options = options()?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut recipes = recipe::load_all(&root.join("recipes"))?;
    if options.command == "list" {
        for (id, r) in &recipes {
            let skip = r
                .skip
                .as_deref()
                .map(|s| format!("  (skipped: {s})"))
                .unwrap_or_default();
            println!("{id:24} {} {}{skip}", r.name, r.version);
        }
        return Ok(true);
    }
    if options.command != "run" && options.command != "self-check" {
        return Err(USAGE.into());
    }
    if let Some(name) = options
        .names
        .iter()
        .find(|n| !recipes.iter().any(|(id, _)| id == *n))
    {
        return Err(format!("no recipe named {name}; try: openfx-testbench list").into());
    }

    let start = Instant::now();
    let work = root.join("work");
    std::fs::create_dir_all(&work)?;
    sandbox::verify(&work)?;
    let pinned: Pinned = toml::from_str(&std::fs::read_to_string(root.join("tools.toml"))?)?;
    let tools = fetch::tools(&pinned, &work, options.jobs)?;
    let bad = self_check(&root, &work, &pinned, &tools, options.jobs)?;
    let mut healthy = bad.iter().all(|b| b.noticed);
    println!(
        "  noticed {} of {}",
        bad.iter().filter(|b| b.noticed).count(),
        bad.len()
    );
    if options.command == "self-check" {
        return Ok(healthy);
    }

    if !options.names.is_empty() {
        recipes.retain(|(id, _)| options.names.contains(id));
    }
    let packages = test_packages(recipes, &work, &tools, &options);
    for package in &packages {
        println!("  {:24} {}", package.id, package.summary());
        let good = package.plugins.iter().all(|p| !p.worst().is_problem());
        if package.not_tested.is_some() || (package.recipe.known_good && !good) {
            healthy = false;
        }
    }
    let partial = !options.names.is_empty();
    let dir = root.join(if partial { "work/partial" } else { "results" });
    let seconds = start.elapsed().as_secs();
    Results::new(&pinned, healthy, seconds, options.timeout, bad, packages)?.write(&dir)?;
    println!("wrote {}/RESULTS.md after {seconds} seconds", dir.display());
    Ok(healthy)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("the bench itself has a problem; see above");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
