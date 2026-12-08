//! WShort composition root.
//!
//! M1 scope: configuration, logging, safe mode, startup/shutdown ordering and
//! `wshort doctor`. There is deliberately no tray, no hook and no COM adapter yet:
//! those are later milestones and this binary does not pretend otherwise.

#![forbid(unsafe_code)]

mod api;
mod doctor;
mod lifecycle;
mod logging;
mod paths;

use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;

use lifecycle::{App, ConfigService, Service, WatcherService};

const USAGE: &str = "\
wshort — keyboard-first formatting for Microsoft Word

USAGE:
    wshort [OPTIONS]
    wshort api serve [OPTIONS]
    wshort plugin <list|check|load> [OPTIONS]

OPTIONS:
    --doctor              Run environment and configuration checks, then exit
    --json                Machine-readable output (with --doctor or plugin commands)
    --config <PATH>       Use a specific configuration file
    --safe-mode           Ignore user configuration (embedded defaults, no plugins)
    --watch               Keep running and watch the config file until Enter
    -V, --version         Print version
    -h, --help            Print this help

API COMMANDS:
    api serve             Start local loopback API (uses config api settings)

PLUGIN COMMANDS:
    plugin list           Discover plugins and print manifest summary
    plugin check          Discover + dependency plan (no plugin code execution)
    plugin load           Discover + plan + load plugins in runtime (executes plugin code)

EXIT CODES:
    0  success
    1  warnings only (doctor)
    2  errors
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginAction {
    List,
    Check,
    Load,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiAction {
    Serve,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Cli {
    doctor: bool,
    json: bool,
    watch: bool,
    safe_mode: bool,
    version: bool,
    help: bool,
    config: Option<PathBuf>,
    plugin: Option<PluginAction>,
    api: Option<ApiAction>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut iter = args.into_iter().peekable();

    match iter.peek().map(String::as_str) {
        Some("plugin") => {
            iter.next();
            let action = iter
                .next()
                .ok_or("plugin requires an action: list, check, or load")?;
            cli.plugin = Some(match action.as_str() {
                "list" => PluginAction::List,
                "check" => PluginAction::Check,
                "load" => PluginAction::Load,
                other => return Err(format!("unknown plugin action '{other}'")),
            });
        }
        Some("api") => {
            iter.next();
            let action = iter.next().ok_or("api requires an action: serve")?;
            cli.api = Some(match action.as_str() {
                "serve" => ApiAction::Serve,
                other => return Err(format!("unknown api action '{other}'")),
            });
        }
        _ => {}
    }

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--doctor" => cli.doctor = true,
            "--json" => cli.json = true,
            "--watch" => cli.watch = true,
            "--safe-mode" => cli.safe_mode = true,
            "--version" | "-V" => cli.version = true,
            "--help" | "-h" => cli.help = true,
            "--config" => {
                let value = iter.next().ok_or("--config requires a path")?;
                cli.config = Some(PathBuf::from(value));
            }
            other => {
                if let Some(value) = other.strip_prefix("--config=") {
                    if value.is_empty() {
                        return Err("--config requires a path".to_string());
                    }
                    cli.config = Some(PathBuf::from(value));
                } else {
                    return Err(format!("unknown argument '{other}'"));
                }
            }
        }
    }

    if cli.json && !cli.doctor && cli.plugin.is_none() {
        return Err("--json is only valid with --doctor or plugin commands".to_string());
    }

    Ok(cli)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(args) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    if cli.help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if cli.version {
        println!("wshort {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    run(cli)
}

fn plugin_host_versions() -> wshort_plugin::HostVersions {
    wshort_plugin::HostVersions::new(
        semver::Version::parse("1.0.0").unwrap_or_else(|_| semver::Version::new(1, 0, 0)),
        semver::Version::parse(env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
    )
}

fn run_api_serve(config_path: &std::path::Path, safe_mode: bool) -> ExitCode {
    let store = wshort_config::ConfigStore::new(config_path);
    let inspected = store.inspect();
    let mut config = if safe_mode {
        wshort_config::Config::default()
    } else {
        inspected.config.clone().unwrap_or_default()
    };
    config.api.enabled = true;

    let log_dir = paths::log_dir();
    let logging_cfg = config.logging.clone();
    if let Err(error) = logging::init(&log_dir, &logging_cfg) {
        eprintln!("warning: file logging disabled ({error}); continuing with stderr only");
    }

    let mut service = api::ApiService::from_config(config_path, &config);
    if let Err(error) = service.start() {
        let info = error.info();
        eprintln!("wshort api: {error} [{}]", info.code);
        eprintln!("trace id: {}", info.trace_id);
        return ExitCode::from(2);
    }
    let port = service.local_port().unwrap_or(config.api.port);
    println!("wshort api serving on 127.0.0.1:{port} - press Enter to stop");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    service.stop();
    ExitCode::SUCCESS
}
fn run_plugin(action: PluginAction, config_path: &std::path::Path, json: bool) -> ExitCode {
    let plugins_dir = config_path
        .parent()
        .map(|p| p.join("plugins"))
        .unwrap_or_else(paths::plugins_dir);
    let host = plugin_host_versions();
    let limits = wshort_plugin::DiscoveryLimits::default();

    match action {
        PluginAction::List | PluginAction::Check => {
            let discovered = match wshort_plugin::discover(&plugins_dir, &host, &limits) {
                Ok(p) => p,
                Err(error) => {
                    eprintln!("plugin discovery failed: {error} [{}]", error.code());
                    return ExitCode::from(2);
                }
            };
            let plan = match wshort_plugin::plan_discovered(&discovered) {
                Ok(p) => p,
                Err(error) => {
                    eprintln!("plugin plan failed: {error} [{}]", error.code());
                    return ExitCode::from(2);
                }
            };
            if json {
                let report = serde_json::json!({
                    "pluginsDir": plugins_dir.display().to_string(),
                    "discovered": discovered.iter().map(|p| serde_json::json!({
                        "id": p.manifest.id,
                        "version": p.manifest.version.to_string(),
                        "entry": p.manifest.entry,
                        "permissions": p.manifest.permissions.iter().map(|perm| perm.as_str()).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                    "loadOrder": plan.order(),
                    "blocked": plan.blocked().iter().map(|(id, reason)| serde_json::json!({"id": id, "reason": reason.to_string()})).collect::<Vec<_>>(),
                });
                match serde_json::to_string_pretty(&report) {
                    Ok(text) => println!("{text}"),
                    Err(error) => eprintln!("error: could not serialize report: {error}"),
                }
            } else {
                println!("plugins: {}", plugins_dir.display());
                for p in &discovered {
                    println!(
                        "  - {}@{} ({})",
                        p.manifest.id, p.manifest.version, p.manifest.entry
                    );
                }
                println!(
                    "load order: {}",
                    if plan.order().is_empty() {
                        "(none)".to_string()
                    } else {
                        plan.order().join(", ")
                    }
                );
                for (id, reason) in plan.blocked() {
                    println!("  blocked: {id}: {reason}");
                }
            }
            if plan.blocked().is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        PluginAction::Load => {
            let rt = match tokio::runtime::Runtime::new() {
                Ok(rt) => rt,
                Err(error) => {
                    eprintln!("error: could not create tokio runtime: {error}");
                    return ExitCode::from(2);
                }
            };
            rt.block_on(async {
                struct NoopHost;
                impl wshort_runtime::HostDispatcher for NoopHost {
                    fn call(
                        &self,
                        _plugin: wshort_runtime::PluginId,
                        _permissions: wshort_runtime::PermissionSet,
                        _method: wshort_runtime::HostMethod,
                        _params: serde_json::Value,
                    ) -> wshort_runtime::HostFuture {
                        Box::pin(async { Ok(serde_json::Value::Null) })
                    }
                }
                let runtime = wshort_runtime::RuntimeHandle::new(
                    wshort_runtime::RuntimeConfig::new(std::sync::Arc::new(NoopHost)),
                );
                let report = match wshort_runtime::load_directory(&runtime, &plugins_dir, &host, &limits).await {
                    Ok(r) => r,
                    Err(error) => {
                        eprintln!("plugin load failed: {error} [{}]", error.code());
                        let _ = runtime.shutdown().await;
                        return ExitCode::from(2);
                    }
                };
                let mut has_error = false;
                for p in &report.plugins {
                    let status = if p.quarantined { "quarantined" } else { p.state.as_str() };
                    if json {
                        // printed below
                    } else {
                        println!("{status:12} {}", p.id);
                        if let Some(err) = &p.error {
                            println!("             {} [{}]", err, err.code());
                        }
                    }
                    if p.error.is_some() || p.blocked.is_some() {
                        has_error = true;
                    }
                }
                if json {
                    let out = serde_json::json!({
                        "pluginsDir": plugins_dir.display().to_string(),
                        "plugins": report.plugins.iter().map(|p| serde_json::json!({
                            "id": p.id,
                            "state": p.state.as_str(),
                            "quarantined": p.quarantined,
                            "error": p.error.as_ref().map(|e| serde_json::json!({"code": e.code(), "message": e.to_string()})),
                        })).collect::<Vec<_>>(),
                    });
                    if let Ok(text) = serde_json::to_string_pretty(&out) {
                        println!("{text}");
                    }
                }
                let _ = runtime.shutdown().await;
                if has_error { ExitCode::from(1) } else { ExitCode::SUCCESS }
            })
        }
    }
}

fn run(cli: Cli) -> ExitCode {
    let config_path = cli.config.clone().unwrap_or_else(paths::config_path);

    if let Some(action) = cli.plugin {
        return run_plugin(action, &config_path, cli.json);
    }

    if let Some(ApiAction::Serve) = cli.api {
        return run_api_serve(&config_path, cli.safe_mode);
    }

    if cli.doctor {
        let report = doctor::run(config_path);
        if cli.json {
            match serde_json::to_string_pretty(&report) {
                Ok(text) => println!("{text}"),
                Err(error) => eprintln!("error: could not serialize report: {error}"),
            }
        } else {
            print!("{}", report.render());
        }
        return ExitCode::from(report.exit_code());
    }

    // Logging level comes from config, but a broken config must still be logged.
    let store = wshort_config::ConfigStore::new(&config_path);
    let inspected = store.inspect();
    let logging_cfg = inspected
        .config
        .as_ref()
        .map(|c| c.logging.clone())
        .unwrap_or_default();

    let log_dir = paths::log_dir();
    if let Err(error) = logging::init(&log_dir, &logging_cfg) {
        eprintln!("warning: file logging disabled ({error}); continuing with stderr only");
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        config = %config_path.display(),
        safe_mode = cli.safe_mode,
        "wshort starting"
    );

    let mut app = App::new();
    let config_service = ConfigService::new(store, cli.safe_mode);
    let config_handle = config_service.handle();
    app.register(Box::new(config_service));
    app.register(Box::new(WatcherService::new(config_path.clone())));

    let api_config = if cli.safe_mode {
        wshort_config::Config::default()
    } else {
        inspected.config.clone().unwrap_or_default()
    };
    app.register(Box::new(api::ApiService::from_config(
        &config_path,
        &api_config,
    )));

    if let Err(error) = app.start() {
        let info = error.info();
        tracing::error!(code = %info.code, class = ?info.class, trace_id = %info.trace_id, %error);
        eprintln!("wshort: {error} [{}]", info.code);
        eprintln!("trace id: {}", info.trace_id);
        return ExitCode::from(2);
    }

    let config = config_handle.lock().ok().and_then(|slot| slot.clone());
    match &config {
        Some(config) => {
            println!("wshort {} — ready", env!("CARGO_PKG_VERSION"));
            println!("  config      : {}", config_path.display());
            println!("  logs        : {}", log_dir.display());
            println!("  plugins     : {}", paths::plugins_dir().display());
            println!(
                "  shortcuts   : {} ({} binding(s), capture={:?})",
                if config.shortcuts.enabled {
                    "enabled"
                } else {
                    "disabled"
                },
                config.shortcuts.bindings.len(),
                config.shortcuts.capture_mode
            );
            println!(
                "  local API   : {}",
                if config.api.enabled {
                    format!("enabled on port {}", config.api.port)
                } else {
                    "disabled".to_string()
                }
            );
            if cli.safe_mode {
                println!("  mode        : SAFE (user config ignored)");
            }
            for warning in &inspected.report.warnings {
                println!("  warning     : {} — {}", warning.path, warning.message);
            }
        }
        None => {
            eprintln!("wshort: internal error: configuration service produced no config");
            app.shutdown();
            return ExitCode::from(2);
        }
    }

    if cli.watch {
        println!("\nwatching config — press Enter to exit");
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
    }

    app.shutdown();
    tracing::info!("wshort stopped");
    ExitCode::SUCCESS
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        parse_args(args.iter().map(|s| (*s).to_string()))
    }

    #[test]
    fn defaults_are_all_false() {
        assert_eq!(parse(&[]).unwrap(), Cli::default());
    }

    #[test]
    fn parses_flags_and_config_path() {
        let cli = parse(&[
            "--doctor",
            "--json",
            "--config",
            "/tmp/x.toml",
            "--safe-mode",
        ])
        .unwrap();
        assert!(cli.doctor && cli.json && cli.safe_mode);
        assert_eq!(cli.config.unwrap().to_str(), Some("/tmp/x.toml"));
    }

    #[test]
    fn parses_equals_form() {
        let cli = parse(&["--config=/tmp/y.toml"]).unwrap();
        assert_eq!(cli.config.unwrap().to_str(), Some("/tmp/y.toml"));
    }

    #[test]
    fn rejects_unknown_argument() {
        assert!(parse(&["--nope"]).is_err());
    }

    #[test]
    fn rejects_missing_config_value() {
        assert!(parse(&["--config"]).is_err());
    }

    #[test]
    fn rejects_json_without_doctor() {
        assert!(parse(&["--json"]).is_err());
    }
}
