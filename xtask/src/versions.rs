//! `cargo xtask versions [BASE]`: every plugin whose files changed since
//! the last release has a higher LV2 version than in that release.
//!
//! Hosts tell two copies of a plugin apart by its `lv2:minorVersion` and
//! `lv2:microVersion` (lilv keeps the highest), so a release that changes
//! a plugin must raise them: OpenRig ships OR FX built into its image and
//! must prefer a newer copy from its store. See docs/DESIGN.md, "Plugin
//! versions".
//!
//! BASE is the last release tag before `HEAD` by default. A plugin crate
//! changed when its sources, LV2 library or presets changed, or a crate
//! that goes into every bundle did (`orx-dsp`, `orx-simd`, `orx-plugin`,
//! `orx-lv2`); tests, benches and goldens do not count. Each version
//! declared in its `src/info.rs` (one per plugin of the crate) must then
//! be higher than at BASE. A crate new since BASE starts where it likes.
//!
//! Between releases the workspace version still equals BASE's and the
//! check only notes what will need a bump; once the release is prepared
//! (the workspace version moved on), it fails on any plugin left behind.

use crate::paths;
use crate::report::Report;
use orx_plugin::Version;
use std::path::Path;
use std::process::Command;

/// Crates compiled into every bundle
const SHARED: [&str; 4] = ["crates/orx-dsp", "crates/orx-simd", "crates/orx-plugin", "crates/orx-lv2"];

pub fn run(base: Option<&str>, report: &mut Report) -> Result<(), String> {
    let base = match base {
        Some(b) => b.to_string(),
        None => git(&["describe", "--tags", "--abbrev=0", "--match", "v*", "HEAD^"])?,
    };
    let workspace = paths::workspace();
    let now = workspace_version(&std::fs::read_to_string(workspace.join("Cargo.toml")).unwrap_or_default());
    let then = workspace_version(&git(&["show", &format!("{base}:Cargo.toml")])?);
    let enforce = now != then;

    let shared_changed = !changed(&base, &SHARED.map(String::from))?.is_empty();
    let mut dirs: Vec<_> = std::fs::read_dir(workspace.join("plugins"))
        .map_err(|e| format!("plugins: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("src/info.rs").is_file())
        .collect();
    dirs.sort();

    let mut behind = Vec::new();
    for dir in &dirs {
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let info = format!("plugins/{name}/src/info.rs");
        let current = declared(&std::fs::read_to_string(workspace.join(&info)).unwrap_or_default());
        let Ok(released) = git(&["show", &format!("{base}:{info}")]) else {
            report.pass("versions", &format!("{name}: new since {base}, at {}", list(&current)));
            continue;
        };
        let released = declared(&released);
        let own = changed(&base, &[format!("plugins/{name}")])?;
        if !shared_changed && own.is_empty() {
            report.pass("versions", &format!("{name}: unchanged since {base}"));
            continue;
        }
        let raised = current.len() == released.len() && current.iter().zip(&released).all(|(c, r)| newer(*c, *r));
        let why = if own.is_empty() { "the shared crates changed".to_string() } else { own.join(", ") };
        if raised {
            report.pass("versions", &format!("{name}: {} -> {}", list(&released), list(&current)));
        } else {
            behind.push(format!("{name}: still {} ({why})", list(&current)));
        }
    }
    for b in &behind {
        if enforce {
            report.fail("versions", &format!("{b}: raise its version in src/info.rs"));
        } else {
            report.note("versions", &format!("{b}: will need a higher version in the next release"));
        }
    }
    if !enforce && !behind.is_empty() {
        report.note("versions", &format!("workspace still at {then} as in {base}: not enforced until the release"));
    }
    Ok(())
}

/// Files of `paths` that differ between `base` and the working tree, out
/// of tests, benches and goldens
fn changed(base: &str, paths: &[String]) -> Result<Vec<String>, String> {
    let mut args = vec!["diff".to_string(), "--name-only".into(), base.into(), "--".into()];
    args.extend(paths.iter().cloned());
    let out = git(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(out.lines().filter(|f| !is_test(f)).map(file_name).collect())
}

fn is_test(path: &str) -> bool {
    path.split('/').any(|part| part == "tests" || part == "benches")
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `version = "..."` of `[workspace.package]`
fn workspace_version(manifest: &str) -> String {
    let package = manifest.split("[workspace.package]").nth(1).unwrap_or_default();
    package
        .lines()
        .find_map(|l| l.trim().strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .unwrap_or_default()
        .to_string()
}

/// Every `Version::parse("...")` of an info.rs, in order
fn declared(source: &str) -> Vec<Version> {
    source.split("Version::parse(\"").skip(1).filter_map(|rest| rest.split('"').next()).map(Version::parse).collect()
}

fn newer(a: Version, b: Version) -> bool {
    (a.minor, a.micro) > (b.minor, b.micro)
}

fn list(versions: &[Version]) -> String {
    let mut all: Vec<String> = versions.iter().map(|v| format!("0.{}.{}", v.minor, v.micro)).collect();
    all.dedup();
    all.join(", ")
}

fn git(args: &[&str]) -> Result<String, String> {
    let out =
        Command::new("git").args(args).current_dir(paths::workspace()).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_declared_versions() {
        let src = r#"version: Version::parse("0.2.0"), x, version: Version::parse("0.2.1"),"#;
        assert_eq!(declared(src), [Version::parse("0.2.0"), Version::parse("0.2.1")]);
    }

    #[test]
    fn reads_the_workspace_version() {
        let manifest = "[package]\nversion = \"9.9.9\"\n[workspace.package]\nversion = \"0.3.0\"\nedition = \"2024\"\n";
        assert_eq!(workspace_version(manifest), "0.3.0");
    }

    #[test]
    fn tests_and_benches_do_not_count() {
        assert!(is_test("plugins/echo/tests/golden/tape.wav"));
        assert!(is_test("plugins/echo/benches/echo.rs"));
        assert!(!is_test("plugins/echo/src/echo.rs"));
    }

    #[test]
    fn a_higher_micro_or_minor_is_newer() {
        let v = Version::parse;
        assert!(newer(v("0.2.1"), v("0.2.0")));
        assert!(newer(v("0.4.0"), v("0.2.9")));
        assert!(!newer(v("0.2.0"), v("0.2.0")));
    }
}
