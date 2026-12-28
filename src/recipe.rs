//! Recipes: one TOML file per download, saying where it comes from and what
//! must be in it.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Name shown in the results.
    pub name: String,
    /// The author's page.
    pub page: String,
    pub license: String,
    /// Where the license was read.
    pub license_url: String,
    pub version: String,
    /// Set instead of a download when the plug-in is left out, with the reason.
    pub skip: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    /// Files that must be in the archive, given by the end of their path.
    #[serde(default)]
    pub expected_files: Vec<String>,
    /// How many Linux bundles the archive must hold.
    #[serde(default = "one")]
    pub bundles: usize,
    /// Test only these bundles of the archive (default: all of them).
    #[serde(default)]
    pub only: Vec<String>,
    /// Set when the plug-in cannot render without a graphics card: why we say so.
    pub gpu_only: Option<String>,
    /// A failure here means the bench itself is broken.
    #[serde(default)]
    pub known_good: bool,
    /// Seconds one host process may take (default: the --timeout value).
    pub timeout: Option<u64>,
    /// What a person found out about a problem the bench reported.
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// Anything else worth telling readers of the results.
    #[serde(default)]
    pub remarks: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    /// The check it explains, such as "clean_picture", or "*" for any problem
    /// or open question that has no finding of its own.
    pub check: String,
    /// "plug-in", "host", "expected" or "unresolved".
    pub fault: Fault,
    pub text: String,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Fault {
    PlugIn,
    Host,
    Expected,
    Unresolved,
}

fn one() -> usize {
    1
}

impl Recipe {
    pub fn parse(text: &str) -> Result<Recipe> {
        let recipe: Recipe = toml::from_str(text)?;
        if recipe.skip.is_none() {
            if !recipe.url.starts_with("https://") {
                return Err("url must start with https://".into());
            }
            if recipe.sha256.len() != 64 {
                return Err("sha256 must be 64 characters".into());
            }
            if recipe.expected_files.is_empty() {
                return Err("expected_files must name at least one file".into());
            }
        }
        Ok(recipe)
    }
}

/// Reads every recipe, sorted by file name. The file name is the short name
/// used on the command line.
pub fn load_all(dir: &Path) -> Result<Vec<(String, Recipe)>> {
    let mut recipes = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let id = path.file_stem().unwrap_or_default().to_string_lossy();
        let recipe = Recipe::parse(&std::fs::read_to_string(&path)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        recipes.push((id.into_owned(), recipe));
    }
    recipes.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(recipes)
}
