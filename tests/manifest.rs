//! The manifest, as the core at the pinned commit reads it.

use std::os::unix::fs::PermissionsExt as _;

use toml::{Table, Value};

fn manifest() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/plugin.toml")).unwrap_or_default()
}

#[test]
fn the_pinned_core_refuses_nothing_in_the_manifest() {
    let read: Result<lemonfiber_plugin::Manifest, _> = toml::from_str(&manifest());
    let refused: Vec<String> = match read {
        Ok(manifest) => lemonfiber_plugin::refusals(&manifest, &[])
            .into_iter()
            .map(|violation| format!("{}: {}", violation.location, violation.message))
            .collect(),
        Err(why) => vec![why.to_string()],
    };
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The digest of the service named for the plugin, which is the upstream the adapter fronts.
fn upstream_digest(manifest: &Table) -> Option<String> {
    let id = manifest
        .get("plugin")
        .and_then(Value::as_table)
        .and_then(|plugin| plugin.get("id"))
        .and_then(Value::as_str)?;
    manifest
        .get("service")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
        .find(|service| service.get("id").and_then(Value::as_str) == Some(id))
        .and_then(|service| service.get("digest"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[test]
fn the_adapter_names_the_image_of_the_configarr_it_fronts() {
    let named: Vec<String> = configarr_adapter::adapter::about()
        .releases
        .into_iter()
        .map(|release| release.digest)
        .collect();
    let upstream = upstream_digest(&manifest().parse().unwrap_or_default());
    assert_eq!(
        upstream.as_deref(),
        Some(configarr_adapter::adapter::DIGEST)
    );
    assert_eq!(named, upstream.into_iter().collect::<Vec<_>>());
}

#[test]
fn configarr_clones_the_guides_and_writes_its_report_where_the_adapter_reads_them() {
    let manifest: Table = toml::from_str(&manifest()).unwrap_or_default();
    let env = manifest
        .get("service")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
        .find(|service| service.get("id").and_then(Value::as_str) == Some("configarr"))
        .and_then(|service| service.get("env"))
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default();
    let named = |key: &str| env.get(key).and_then(Value::as_str).unwrap_or_default();
    let directory = named("CONFIG_LOCATION")
        .strip_suffix(&format!("/{}", configarr_adapter::configarr::CONFIGURATION))
        .unwrap_or_default();

    assert!(!directory.is_empty());
    assert_eq!(
        Some(named("CUSTOM_REPO_ROOT").to_owned()),
        configarr_adapter::configarr::GUIDES
            .first()
            .map(|root| format!("{directory}/{root}"))
    );
    assert_eq!(
        named("CONFIGARR_DIFF_OUTPUT_FILE"),
        format!("{directory}/{}", configarr_adapter::configarr::REPORT)
    );
}

/// The manifest's service for Configarr itself.
fn configarr() -> Option<lemonfiber_plugin::schema::Service> {
    let read: Result<lemonfiber_plugin::Manifest, _> = toml::from_str(&manifest());
    read.ok()?
        .services
        .into_iter()
        .find(|service| service.id == "configarr")
}

#[test]
fn configarr_runs_at_the_times_its_schedule_names() {
    let schedule = configarr()
        .and_then(|service| service.schedule)
        .map(|schedule| (schedule.setting, schedule.default));
    assert_eq!(
        schedule,
        Some(("configarr:schedule".to_owned(), "@daily".to_owned()))
    );
}

/// What the run the manifest starts exits with, and the last line it wrote, where Configarr
/// itself wrote `said` and exited with `exit`.
fn ended(said: &str, exit: i32) -> (Option<i32>, String) {
    let programs = std::env::temp_dir().join(format!("configarr-run-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&programs);
    let node = programs.join("node");
    let _ = std::fs::write(&node, format!("#!/bin/sh\necho '{said}'\nexit {exit}\n"));
    let _ = std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755));
    let path = std::env::var("PATH").unwrap_or_default();
    let args = configarr()
        .and_then(|service| service.args)
        .unwrap_or_default();
    let run = std::process::Command::new("bash")
        .args(args.iter().skip_while(|arg| *arg != "-c"))
        .env("PATH", format!("{}:{path}", programs.display()))
        .output();
    let _ = std::fs::remove_dir_all(&programs);
    run.map(|output| {
        let wrote = String::from_utf8_lossy(&output.stdout).into_owned();
        (
            output.status.code(),
            wrote.lines().last().unwrap_or_default().to_owned(),
        )
    })
    .unwrap_or_default()
}

#[test]
fn a_run_in_which_a_curator_failed_ends_as_failed_with_why_as_its_last_line() {
    let failed = "Failure during configuring: SONARR - series. Error: it did not answer";
    let summary = "Execution Summary";

    assert_eq!(ended(summary, 0), (Some(0), summary.to_owned()));
    assert_eq!(
        ended(&format!("{failed}\n{summary}"), 0),
        (Some(1), failed.to_owned())
    );
    assert_eq!(ended("stopped", 1), (Some(1), "stopped".to_owned()));
}
