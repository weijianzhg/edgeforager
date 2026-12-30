//! Inspect the selected installation without creating a profile or starting a watch.
//! Neither format prints paths, model names, private inputs or raw subprocess errors.
use crate::{analyst, decisions, home, mandates, plan::Settings, profile, root};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value as V, json};
use std::{env, ffi::CString, os::unix::ffi::OsStrExt, path::Path};

#[derive(Serialize)]
struct Check {
    name: &'static str,
    status: &'static str,
    message: String,
}

#[derive(Default)]
struct Report(Vec<Check>);

impl Report {
    fn add(&mut self, name: &'static str, status: &'static str, message: impl Into<String>) {
        self.0.push(Check {
            name,
            status,
            message: message.into(),
        });
    }

    fn display(&self, as_json: bool) -> Result<()> {
        let ok = self.0.iter().all(|c| c.status != "fail");
        if as_json {
            println!("{}", json!({"ok":ok,"checks":self.0}));
        } else {
            println!("EdgeForager diagnostics\n");
            for c in &self.0 {
                println!(
                    "  {:4}  {:14} {}",
                    c.status.to_uppercase(),
                    c.name,
                    c.message
                );
            }
        }
        ensure!(ok, "Some checks failed. See the suggested fixes above.");
        Ok(())
    }

    fn storage(&mut self) {
        // Inspect the containing volume without creating an absent profile.
        let base = std::path::absolute(home()).unwrap_or_else(|_| home());
        let parent = base
            .ancestors()
            .find(|dir| !matches!(dir.try_exists(), Ok(false)));
        let Some(dir) = parent.filter(|p| p.is_dir() && accessible(p, libc::W_OK | libc::X_OK))
        else {
            self.add(
                "storage",
                "fail",
                "Choose a writable profile directory with EDGEFORAGER_HOME.",
            );
            return;
        };
        let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else {
            self.add("storage", "fail", "Check the EDGEFORAGER_HOME path.");
            return;
        };
        let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: path is NUL-terminated and statvfs initializes info only on success.
        if unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) } != 0 {
            self.add(
                "storage",
                "warn",
                "Check free disk space on the profile volume.",
            );
            return;
        }
        // SAFETY: statvfs succeeded above.
        let info = unsafe { info.assume_init() };
        let gib = info.f_bavail as f64 * info.f_frsize as f64 / (1u64 << 30) as f64;
        if gib < 1.0 {
            self.add(
                "storage",
                if gib == 0.0 { "fail" } else { "warn" },
                "Less than 1 GiB free on the profile volume. Free space before saving research.",
            );
        } else {
            self.add(
                "storage",
                "pass",
                format!("{gib:.1} GiB free on the profile volume."),
            );
        }
    }

    fn configuration(&mut self) -> Option<V> {
        if matches!(home().join("profile.json").try_exists(), Ok(false)) {
            self.add(
                "profile",
                "warn",
                "No profile yet. Run edgeforager setup before a live watch.",
            );
            self.add("notifications", "skip", "No profile to check.");
            self.add("model", "skip", "The starter watches need no model.");
            return None;
        }
        let Ok(p) = profile() else {
            self.add(
                "profile",
                "fail",
                "Cannot read profile.json. Check permissions and JSON or restore a backup.",
            );
            return None;
        };
        match decisions::notifications(&p["notifications"]) {
            Ok(n) if n["mode"] == "local" => {
                self.add("notifications", "pass", "Local notifications selected.")
            }
            Ok(n) if n["channel"] == "telegram" && !decisions::telegram::authorized(&n) => self
                .add(
                    "notifications",
                    "fail",
                    "Telegram pairing is invalid. Review edgeforager alerts status and pair again.",
                ),
            Ok(n) if n["delivery"] == "muted" => self.add(
                "notifications",
                "warn",
                "Alerts are muted. Review Profile settings → Alerts.",
            ),
            Ok(_) => self.add(
                "notifications",
                "pass",
                "Delivery settings checked. No test message sent.",
            ),
            Err(_) => self.add(
                "notifications",
                "fail",
                "Invalid alert settings. Review Profile settings → Alerts.",
            ),
        }

        // Use the read-only parser directly. mandates::load would create a lock
        // in the user's workspace even if they only wanted a diagnosis.
        let Ok(roster) = Settings::load().and_then(|s| mandates::entries(&p, s)) else {
            self.add(
                "profile",
                "fail",
                "Check collection.json and mandates.json. Retry edgeforager watch --dry-run.",
            );
            return None;
        };
        let count = roster.iter().filter(|m| m.enabled).count();
        if count == 0 {
            self.add(
                "profile",
                "warn",
                "All mandates are paused. Enable a mandate to start watching.",
            );
            self.add("model", "skip", "No active mandates.");
            return None;
        }
        if roster.iter().filter(|m| m.enabled).any(|m| {
            m.settings.plan("", true).is_err()
                || crate::sources::scheduled::check_access(&m.settings.plugins).is_err()
        }) {
            self.add(
                "profile",
                "fail",
                "Check enabled feeds and provider access with edgeforager watch --dry-run.",
            );
        } else {
            self.add("profile", "pass", format!("Enabled mandates: {count}."));
        }
        if mandates::is_prices_only(&roster) {
            self.add("model", "skip", "Active watches need no model.");
            return None;
        }
        let id = p["active_chat_model"].as_str().unwrap_or_default();
        let Ok(catalog) = analyst::models() else {
            self.add(
                "model",
                "fail",
                "Cannot read the model catalog. Check edgeforager models list.",
            );
            return None;
        };
        let spec = &catalog[id];
        match spec["backend"].as_str().filter(|_| spec["role"] == "chat") {
            Some("external-openai") if analyst::check_endpoint(id).is_ok() => self.add(
                "model",
                "pass",
                "Loopback server lists the configured model. No inference requested.",
            ),
            Some("external-openai") => self.add(
                "model",
                "fail",
                "Check the local server, alias and key file in models.local.json.",
            ),
            Some("bedrock") => {
                self.add("model", "warn", "Bedrock access untested. Check AWS credentials and supply --bedrock-region for hosted scans.");
                return None;
            }
            Some("llama-server") if spec["installed"] != true => self.add(
                "model",
                "fail",
                "Model weights are missing or incomplete. Check edgeforager models list.",
            ),
            Some("llama-server") if analyst::llama_server().is_ok_and(|p| executable(&p)) => self
                .add(
                    "model",
                    "pass",
                    "Weights and llama-server found. Inference has not been started.",
                ),
            Some("llama-server") => self.add(
                "model",
                "fail",
                "Install llama-server or set EDGEFORAGER_LLAMA_SERVER to its executable.",
            ),
            _ => {
                self.add("model", "fail", "Select a chat model with edgeforager models list and edgeforager models use MODEL.");
                return None;
            }
        }
        Some(spec.clone())
    }

    fn resources(&mut self, spec: Option<&V>) {
        let Ok(sample) = analyst::resources() else {
            self.add(
                "memory",
                "warn",
                "Resource readings unavailable. Run edgeforager resources.",
            );
            return;
        };
        let sample = analyst::for_model(sample, spec.unwrap_or(&V::Null));
        let Some(available) = sample["memory_available_bytes"].as_u64() else {
            self.add(
                "memory",
                "warn",
                "Unable to measure available memory. Check edgeforager resources.",
            );
            return;
        };
        let amount = format!(
            "{:.1} GiB available",
            available as f64 / (1u64 << 30) as f64
        );
        if let Some(model) = spec {
            if sample["safe_to_start"] != true {
                self.add(
                    "memory",
                    "fail",
                    format!(
                        "{amount}. {}. Check edgeforager resources.",
                        sample["reason"]
                            .as_str()
                            .unwrap_or("Check model resource limits")
                            .trim_end_matches('.')
                    ),
                );
                return;
            }
            if let Ok(reserve) = analyst::model_reserve_bytes(model)
                && available
                    <= sample["memory_floor_bytes"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_add(reserve)
            {
                self.add(
                    "memory",
                    "fail",
                    format!("{amount}. Free memory or select a smaller model."),
                );
                return;
            }
        }
        self.add("memory", "pass", amount);
    }

    fn gateway(&mut self, sandbox: bool) {
        if !executable(Path::new(crate::TIMEOUT)) {
            self.add(
                "gateway",
                "fail",
                if cfg!(target_os = "macos") {
                    "Install gtimeout with brew install coreutils."
                } else {
                    "Install GNU coreutils for timeout."
                },
            );
        } else if !executable(Path::new("openshell")) {
            self.add(
                "gateway",
                "fail",
                "Install OpenShell and connect a gateway. Check openshell status -o json.",
            );
        } else if !connected() {
            self.add(
                "gateway",
                "fail",
                if cfg!(target_os = "macos") {
                    "Connect a local HTTPS OpenShell gateway. Check openshell status -o json."
                } else {
                    "Connect an OpenShell gateway. Check openshell status -o json."
                },
            );
        } else {
            self.add("gateway", "pass", "OpenShell is connected.");
            if !sandbox {
                self.add("sandbox", "skip", "Launch untested. Run edgeforager doctor --sandbox to test a temporary collector.");
            } else if crate::collection::probe_sandbox().is_ok() {
                self.add(
                    "sandbox",
                    "pass",
                    "Collector policy and worker version verified. Temporary sandbox deleted.",
                );
            } else {
                self.add("sandbox", "fail", if cfg!(target_os="macos") {
                    "Check gateway logs, runtime, image access and cleanup. For the VM driver, brew install e2fsprogs and expose mke2fs or mkfs.ext4 on the gateway service PATH. See docs/macos.md."
                } else {
                    "Check the gateway runtime, Debian image access, collector policy and cleanup in OpenShell logs."
                });
            }
            return;
        }
        self.add("sandbox", "skip", "Connect the gateway first.");
    }
}

fn connected() -> bool {
    // On macOS openshell() itself validates and pins the loopback endpoint.
    let Ok(mut cmd) = analyst::openshell(15) else {
        return false;
    };
    if cfg!(target_os = "macos") {
        return true;
    }
    cmd.args(["status", "-o", "json"])
        .output()
        .is_ok_and(|out| {
            out.status.success()
                && serde_json::from_slice::<V>(&out.stdout)
                    .is_ok_and(|v| v["status"] == "connected")
        })
}

fn accessible(path: &Path, mode: libc::c_int) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: path is NUL-terminated and mode is an access(2) flag set.
    unsafe { libc::access(path.as_ptr(), mode) == 0 }
}

fn executable(path: &Path) -> bool {
    let valid = |p: &Path| p.is_file() && accessible(p, libc::X_OK);
    if path.components().count() != 1 {
        return valid(path);
    }
    env::home_dir()
        .into_iter()
        .map(|h| h.join(".local/bin"))
        .chain(env::split_paths(&env::var_os("PATH").unwrap_or_default()))
        .any(|dir| valid(&dir.join(path)))
}

pub fn run(as_json: bool, sandbox: bool) -> Result<()> {
    let mut report = Report::default();
    let version = env!("CARGO_PKG_VERSION");
    report.add(
        "platform",
        "pass",
        format!("{} ({})", env::consts::OS, env::consts::ARCH),
    );
    if [
        "policies/collector.yaml",
        "policies/agent.yaml",
        "config/models.json",
        "config/sources.json",
    ]
    .iter()
    .all(|path| {
        root()
            .join(path)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
    }) {
        report.add(
            "installation",
            "pass",
            format!("EdgeForager {version} and scan resources found."),
        );
    } else {
        report.add(
            "installation",
            "fail",
            "Missing scan resources. Check EDGEFORAGER_ROOT or reinstall EdgeForager.",
        );
    }
    report.storage();
    let model = report.configuration();
    report.resources(model.as_ref());
    if sandbox && !as_json {
        eprintln!(
            "Testing a temporary OpenShell collector. The first image pull can take a few minutes."
        );
    }
    report.gateway(sandbox);
    report.display(as_json)
}
