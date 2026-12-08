//! Gate checker for frozen benchmark thresholds.
//!
//! Usage:
//! `cargo run -p bench-check -- --phase 1 --thresholds docs/BENCHMARK_THRESHOLDS.toml --results docs/RESULTS.json`

use std::env;
use std::fs;
use std::process;

fn main() {
    match run() {
        Ok(true) => {}
        Ok(false) => process::exit(1),
        Err(error) => {
            eprintln!("bench-check: {error}");
            process::exit(2);
        }
    }
}

fn run() -> Result<bool, String> {
    let mut phase = 1_u32;
    let mut thresholds = "docs/BENCHMARK_THRESHOLDS.toml".to_owned();
    let mut results = "docs/RESULTS.json".to_owned();

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--phase" => {
                phase = args
                    .next()
                    .ok_or("--phase requires a value")?
                    .parse()
                    .map_err(|_| "--phase must be 1 or 2".to_owned())?;
            }
            "--thresholds" => {
                thresholds = args.next().ok_or("--thresholds requires a path")?;
            }
            "--results" => {
                results = args.next().ok_or("--results requires a path")?;
            }
            "-h" | "--help" => {
                println!("usage: bench-check --phase <1|2> [--thresholds PATH] [--results PATH]");
                return Ok(true);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let threshold_text =
        fs::read_to_string(&thresholds).map_err(|error| format!("read {thresholds}: {error}"))?;
    let result_text =
        fs::read_to_string(&results).map_err(|error| format!("read {results}: {error}"))?;

    let threshold_value: toml::Value =
        toml::from_str(&threshold_text).map_err(|error| format!("parse {thresholds}: {error}"))?;
    let result_value: serde_json::Value =
        serde_json::from_str(&result_text).map_err(|error| format!("parse {results}: {error}"))?;

    let sections = threshold_value
        .as_table()
        .ok_or("threshold file must be a table")?;

    let mut failures = Vec::new();
    let mut checks = 0_usize;

    for (section, config) in sections {
        if phase == 1 && section.starts_with("m3_") {
            continue;
        }

        let config = config
            .as_table()
            .ok_or_else(|| format!("threshold section {section} must be a table"))?;
        let observed = result_value
            .get(section)
            .and_then(|value| value.as_object());
        let Some(observed) = observed else {
            failures.push(format!("{section}: missing result section"));
            continue;
        };

        for (metric, limit) in config {
            if matches!(
                metric.as_str(),
                "metric"
                    | "condition"
                    | "payload"
                    | "payload_bytes"
                    | "concurrency"
                    | "samples"
                    | "baseline"
                    | "mode"
                    | "reason"
                    | "triggers_snapshot"
                    | "machine"
            ) {
                continue;
            }

            let Some(limit) = limit
                .as_float()
                .or_else(|| limit.as_integer().map(|value| value as f64))
            else {
                continue;
            };

            let Some(value) = observed.get(metric).and_then(|value| value.as_f64()) else {
                failures.push(format!("{section}.{metric}: missing metric"));
                continue;
            };

            checks += 1;
            if value > limit {
                failures.push(format!(
                    "{section}.{metric}: observed {value:.3} > limit {limit:.3}"
                ));
            }
        }
    }

    if failures.is_empty() {
        println!("bench-check: phase {phase} passed ({checks} checks)");
        Ok(true)
    } else {
        eprintln!("bench-check: phase {phase} failed ({checks} checks)");
        for failure in failures {
            eprintln!("  - {failure}");
        }
        Ok(false)
    }
}
