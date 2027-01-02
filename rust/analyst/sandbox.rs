use super::*;
use crate::{guest_binary, root};
use std::{io::BufReader, process::Child};
use wait_timeout::ChildExt;

#[derive(Debug)]
pub(crate) struct StudyWindowEnded;

impl std::fmt::Display for StudyWindowEnded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Research time exhausted")
    }
}

impl std::error::Error for StudyWindowEnded {}

// Setup and turn budgets are rounded down separately. The broker can run out
// of time just before the scheduler's absolute deadline.
fn chat_budget(role: &str, limit: Duration, elapsed: Duration) -> Result<Duration> {
    let left = limit.saturating_sub(elapsed);
    if role == "research" && left <= Duration::from_secs(5) {
        return Err(StudyWindowEnded.into());
    }
    ensure!(!left.is_zero(), "Agent timed out");
    Ok(left)
}

fn cli(seconds: u64) -> Command {
    let mut cmd = clean(crate::TIMEOUT);
    cmd.args(["--kill-after=5", &seconds.to_string(), "openshell"]);
    cmd
}

fn local_gateway(status: &V) -> Result<String> {
    let server = status["server"]
        .as_str()
        .context("Missing OpenShell gateway endpoint")?;
    let url = url::Url::parse(server)?;
    ensure!(
        status["status"] == "connected"
            && url.scheme() == "https"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "Select a connected local HTTPS OpenShell gateway before starting private research"
    );
    Ok(server.to_owned())
}

// The collector, analyst and verifier must use the same gateway, even if
// another terminal changes the active OpenShell profile during a scan.
static ENDPOINT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
pub(super) fn pinned_gateway() -> Result<&'static str> {
    if let Some(url) = ENDPOINT.get() {
        return Ok(url);
    }
    let out = cli(15)
        .env_remove("OPENSHELL_GATEWAY_INSECURE")
        .args(["status", "-o", "json"])
        .stdin(Stdio::null())
        .output()
        .context("Check the timeout command and OpenShell")?;
    ensure!(out.status.success(), "Check openshell status on this host");
    let endpoint = local_gateway(&serde_json::from_slice(&out.stdout)?)?;
    Ok(ENDPOINT.get_or_init(|| endpoint))
}

#[derive(Debug)]
pub(crate) struct GatewayUnavailable;

impl std::fmt::Display for GatewayUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenShell gateway unavailable")
    }
}

pub(crate) fn openshell(seconds: u64) -> Result<Command> {
    let mut cmd = cli(seconds);
    cmd.stdin(Stdio::null());
    if cfg!(target_os = "macos") || docker_enabled() || ENDPOINT.get().is_some() {
        cmd.env_remove("OPENSHELL_GATEWAY_INSECURE").env(
            "OPENSHELL_GATEWAY_ENDPOINT",
            pinned_gateway().context(GatewayUnavailable)?,
        );
    }
    Ok(cmd)
}

#[test]
fn private_research_requires_a_connected_loopback_gateway_when_pinned() {
    for server in [
        "https://localhost:17670",
        "https://127.0.0.1:17670",
        "https://[::1]:17670",
    ] {
        assert!(local_gateway(&json!({"server":server,"status":"connected"})).is_ok());
        assert!(local_gateway(&json!({"server":server,"status":"disconnected"})).is_err());
    }
    for server in [
        "https://localhost.example.org",
        "http://localhost",
        "https://localhost@other.test",
        "https://localhost/path",
    ] {
        assert!(local_gateway(&json!({"server":server,"status":"connected"})).is_err());
    }
}

fn shell(args: &[&str]) -> Result<Vec<u8>> {
    ensure!(
        args.get(1) == Some(&"delete") || !crate::stopping(),
        "Analysis cancelled"
    );
    let out = openshell(90)?
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("Start OpenShell")?;
    ensure!(
        out.status.success(),
        "OpenShell {} {} failed ({})",
        args[0],
        args[1],
        out.status
    );
    Ok(out.stdout)
}
fn policy_ok(p: &V, name: &str) -> bool {
    p["sandbox"] == name
        && p["status"] == "effective"
        && p["policy"]["version"] == 1
        && p["policy"]
            .get("network_policies")
            .is_none_or(|net| net.as_object().is_some_and(|m| m.is_empty()))
}

// The VM driver supplies /sandbox. Docker uses the image's WORKDIR instead.
// Keep selection explicit and restrict it to the two versioned images.
fn docker_enabled() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("EDGEFORAGER_OPENSHELL_DOCKER").as_deref()
            == Some(std::ffi::OsStr::new("1"))
}

fn agent_image(docker: bool) -> &'static str {
    if docker {
        "localhost/edgeforager-openclaw:2026.12.27"
    } else {
        "ghcr.io/openclaw/openclaw:2026.12.27"
    }
}

#[test]
fn openclaw_release_matches_vm_wsl_and_ec2() {
    let vm = agent_image(false);
    let version = vm.strip_prefix("ghcr.io/openclaw/openclaw:").unwrap();
    assert_eq!(version, "2026.12.27");
    assert_eq!(
        agent_image(true),
        format!("localhost/edgeforager-openclaw:{version}")
    );
    let script = include_str!("../../deploy/wsl.sh");
    let digest = script
        .lines()
        .find_map(|line| line.strip_prefix(&format!("FROM {vm}@sha256:")))
        .unwrap();
    assert_eq!(
        digest,
        "d79d3e568b873ffb5980f8938b0eb21cd9082bde30104c8d057a6143971e8033"
    );
    assert!(
        script
            .lines()
            .any(|line| line == format!("image={}", agent_image(true)))
    );
    assert!(script.contains("WORKDIR /sandbox\n"));
    let documents = include_str!("../../deploy/documents.sh");
    let workflow = include_str!("../../.github/workflows/private-files.yml");
    let base = format!("FROM {vm}@sha256:{digest}");
    for build in [documents, workflow] {
        assert!(build.lines().any(|line| line.trim() == base));
    }
    assert!(workflow.contains(&format!("--tag {} ", agent_image(true))));
    assert!(documents.contains(&format!(
        "image=localhost/edgeforager-documents:{version}\n"
    )));
    assert!(documents.contains(&format!("documents-{version}.tar\"")));
    let ec2 = include_str!("../../deploy/ec2/prepare-ubuntu.sh");
    assert!(
        ec2.lines()
            .any(|line| line == format!("openclaw_version={version}"))
    );
    assert!(ec2.contains(r#"-g "openclaw@$openclaw_version""#));
}

// A prepared turn has a new, disposable workspace and only the static role
// instructions. Until the host binds a request it has no project or model data.
struct Started {
    session: String,
    proc: Turn,
    start: Instant,
    job: V,
}

impl Started {
    fn expired(&mut self, ttl: Duration) -> bool {
        self.start.elapsed() >= ttl || !matches!(self.proc.0.try_wait(), Ok(None))
    }
}

#[test]
fn prepared_turn_must_still_be_running_and_fresh_after_collection() -> Result<()> {
    let mut turn = Started {
        session: String::new(),
        proc: Turn(Command::new("sleep").arg("60").spawn()?),
        start: Instant::now(),
        job: V::Null,
    };
    let ttl = Duration::from_secs(45);
    assert!(!turn.expired(ttl));
    assert!(turn.expired(Duration::ZERO));
    turn.proc.0.kill()?;
    turn.proc.0.wait()?;
    assert!(turn.expired(ttl));
    Ok(())
}

pub(crate) struct Sandbox {
    prepared: std::sync::Mutex<Option<Started>>,
    pub(super) progress: Option<ProjectProgress>,
    pub(super) project_schema: Option<V>,
    pub name: String,
    pub(super) has_files: bool,
    pub(super) review: Option<review::Review>,
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        self.prepared
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if !self.name.is_empty() && shell(&["sandbox", "delete", &self.name]).is_err() {
            eprintln!("Check cleanup of OpenShell sandbox {}", self.name);
        }
    }
}
impl Sandbox {
    pub fn create() -> Result<Self> {
        Self::launch("b", agent_image(docker_enabled()))
    }
    pub fn validator() -> Result<Self> {
        Self::launch("c", agent_image(docker_enabled()))
    }
    pub fn documents() -> Result<Self> {
        // No fallback to an image without the offline document tools.
        let image = if docker_enabled() {
            "localhost/edgeforager-documents:2026.12.27".to_owned()
        } else {
            let path = crate::home().join("documents-2026.12.27.tar");
            ensure!(
                path.is_file(),
                "Prepare the offline file image with deploy/documents.sh first"
            );
            path.canonicalize()?
                .to_str()
                .context("Invalid image path")?
                .to_owned()
        };
        let sb = Self::launch("b", &image)?;
        sb.exec(&["sh","-ec","test $(id -u) != 0 && test -x /usr/bin/tesseract && test -x /usr/bin/pdftotext && test -x /usr/bin/pdftoppm && test -x /usr/bin/timeout"])?;
        Ok(sb)
    }
    fn launch(role: &str, image: &str) -> Result<Self> {
        let name = format!("ef-{role}-{}", hex::encode(rand::random::<[u8; 7]>()));
        let policy = root().join("policies/agent.yaml");
        let out = openshell(360)?
            .args([
                "sandbox", "create", "--name", &name, "--from", image, "--policy",
            ])
            .arg(policy)
            .args([
                "--no-auto-providers",
                "--detach",
                "--no-keep",
                "--",
                "sleep",
                "3600",
            ])
            .stdin(Stdio::null())
            .output()?;
        // A timeout may mean the gateway already created our unique sandbox. An
        // explicit rejection may mean the name belongs to someone else.
        if !out.status.success() && !matches!(out.status.code(), None | Some(124 | 137)) {
            bail!("OpenShell creation rejected ({})", out.status);
        }
        let sb = Sandbox {
            prepared: Default::default(),
            progress: None,
            project_schema: None,
            name,
            review: None,
            has_files: false,
        };
        ensure!(out.status.success(), "OpenShell creation timed out");
        let status: V = serde_json::from_slice(&shell(&[
            "policy", "get", "--full", "-o", "json", &sb.name,
        ])?)?;
        ensure!(
            policy_ok(&status, &sb.name),
            "OpenShell needs an effective offline policy"
        );
        sb.exec(&["mkdir", WORKSPACE])?;
        sb.upload(&guest_binary()?, WORKER)?;
        sb.exec(&["chmod", "0555", WORKER])?;
        Ok(sb)
    }
    fn exec(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut command = vec!["sandbox", "exec", "--no-login-shell", &self.name, "--"];
        command.extend_from_slice(args);
        shell(&command)
    }
    pub fn upload(&self, path: &Path, dest: &str) -> Result<()> {
        shell(&[
            "sandbox",
            "upload",
            "--no-git-ignore",
            &self.name,
            path.to_str().context("Non-UTF-8 staging path")?,
            dest,
        ])?;
        Ok(())
    }
    pub fn stage(&self, directory: &Path) -> Result<()> {
        self.upload(directory, "/sandbox")?;
        self.exec(&[
            "sh",
            "-ec",
            "chmod 0444 /sandbox/inputs/* && chmod 0555 /sandbox/inputs",
        ])?;
        Ok(())
    }
    // Only a clean worker can receive held-out evidence. Never reuse a
    // workspace in which an OpenClaw session could have changed files.
    pub fn verify(job: &V, workbook: Option<&crate::files::Workbook<'_>>) -> Result<V> {
        if workbook.is_some() {
            pinned_gateway()?;
        }
        let sb = Self::validator()?;
        let temp = tempfile::tempdir()?;
        let inputs = temp.path().join("inputs");
        fs::create_dir(&inputs)?;
        crate::save_json(inputs.join("job.json"), job)?;
        let expected = if let Some(book) = workbook {
            sb.network()?;
            Some(book.stage(&inputs)?)
        } else {
            None
        };
        sb.stage(&inputs)?;
        let evidence = if let Some(expected) = expected {
            // No model or analyst commands have executed in this clean C.
            let raw = sb.exec(&[WORKER, "agent-worker", "documents", "portfolio", "1"])?;
            ensure!(raw.len() <= 4097, "Oversized verifier receipt");
            let receipt: crate::files::reader::portfolio::Receipt = serde_json::from_slice(&raw)?;
            receipt.verified(&expected)?
        } else {
            V::Null
        };
        let bytes = sb.exec(&[WORKER, "agent-worker", "validate"])?;
        let answer: V = serde_json::from_slice(&bytes)?;
        ensure!(
            answer == crate::research::validation::worker(job)?,
            "OpenShell C disagrees with the host"
        );
        Ok(json!({"sandbox":sb.name,"result":answer,"workbook":evidence}))
    }
    fn probe(&self, cmd: &str) -> Result<V> {
        let mut data: V = serde_json::from_slice(&self.exec(&[WORKER, "agent-worker", cmd])?)?;
        data["sandbox"] = json!(self.name);
        Ok(data)
    }
    pub fn network(&self) -> Result<V> {
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs_f64();
        let out = openshell(30)?
            .args([
                "sandbox",
                "exec",
                "--no-login-shell",
                &self.name,
                "--",
                WORKER,
                "agent-worker",
                "network",
            ])
            .output()?;
        std::thread::sleep(Duration::from_secs(1));
        let log = shell(&["logs", &self.name, "--since", "5m", "--source", "sandbox"])?;
        let denied = String::from_utf8_lossy(&log).lines().any(|line| {
            line.strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .and_then(|(ts, _)| ts.parse::<f64>().ok())
                .is_some_and(|ts| ts >= start)
                && line.contains("NET:OPEN")
                && line.contains("DENIED")
                && line.contains("-> example.com:443 ")
        });
        ensure!(
            denied && !out.status.success(),
            "No independent OpenShell supervisor denial observed"
        );
        Ok(
            json!({"sandbox":self.name,"supervisor_denied":true,"probe_exit_code":out.status.code()}),
        )
    }
    fn process(&self) -> Result<V> {
        let data = self.probe("process")?;
        ensure!(
            data["pids"].as_array().is_some_and(|p| !p.is_empty()) && data["session_db"] == true,
            "No live OpenClaw session observed inside OpenShell B"
        );
        Ok(data)
    }
    pub(crate) fn prepare_project(spec: &V, prompt: &str) -> Result<Self> {
        let mut sb = Self::create()?;
        if spec["backend"] == "llama-server" {
            let turn = sb.start(Self::job(spec, "edgeforager-local", prompt, "project", 180))?;
            *sb.prepared.get_mut().unwrap() = Some(turn);
        }
        Ok(sb)
    }

    pub(crate) fn preparation_expired(&self, ttl: Duration) -> bool {
        self.prepared
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(|turn| turn.expired(ttl))
    }

    fn job(spec: &V, provider: &str, prompt: &str, role: &str, timeout: u64) -> V {
        let mut cfg = config(spec, provider);
        // Only a private document study may opt a trusted loopback model into
        // inline images. The independent reviewer and normal scans stay text-only.
        let vision =
            role == "documents" && spec["backend"] == "external-openai" && spec["vision"] == true;
        if vision {
            cfg["models"]["providers"][provider]["models"][0]["input"] = json!(["text", "image"]);
        }
        if role == "project" {
            cfg["tools"]["allow"] = json!(["read", "exec"]);
        }
        if role == "validator" {
            cfg["tools"]["allow"] = json!(["read"]);
        }
        json!({"config":cfg,"timeout":timeout,"role":role,"prompt":prompt})
    }

    fn start(&self, job: V) -> Result<Started> {
        let session = Uuid::new_v4().to_string();
        let timeout = job["timeout"].as_u64().context("Missing timeout")?;
        let limit = timeout + 45;
        let start = Instant::now();
        let mut proc = Turn(
            openshell(limit)?
                .args([
                    "sandbox",
                    "exec",
                    "--no-login-shell",
                    "--no-tty",
                    "--timeout",
                    &limit.to_string(),
                    &self.name,
                    "--",
                    WORKER,
                    "agent-worker",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut request = job.clone();
        request["session"] = json!(session);
        writeln!(proc.0.stdin.as_mut().unwrap(), "{request}")?;
        Ok(Started {
            session,
            proc,
            start,
            job,
        })
    }

    pub(super) fn turn(
        &self,
        model: &Model,
        prompt: &str,
        role: &str,
        timeout: u64,
        verify: bool,
        mut active: Option<&mut Marker>,
    ) -> Result<V> {
        model.check()?;
        ensure!(
            (1..=MAX_TURN_SECONDS).contains(&timeout),
            "Invalid agent timeout"
        );
        let job = Self::job(&model.spec, model.provider(), prompt, role, timeout);
        let vision = role == "documents"
            && model.spec["backend"] == "external-openai"
            && model.spec["vision"] == true;
        let ready = self.prepared.lock().unwrap().take();
        let Started {
            session,
            mut proc,
            start,
            ..
        } = match ready {
            Some(mut turn) => {
                ensure!(
                    turn.job == job && role == "project" && turn.proc.0.try_wait()?.is_none(),
                    "Prepared session expired. Send your question again."
                );
                turn
            }
            None => self.start(job)?,
        };
        let mut pipe = proc.0.stdin.take().unwrap();
        let mut reader = BufReader::new(proc.0.stdout.take().unwrap());
        let mut trace = trace::Trace::default();
        let mut helpers = std::collections::HashMap::new();
        let mut completed = 0;
        let mut turn = completion::Turn::new(&model.spec, role, self.has_files);
        let mut probes = json!({});
        let mut limits = false;
        let mut review_input = None;
        let raw: V = loop {
            let (kind, body) = read_frame(&mut reader, BODY)?;
            match kind.as_str() {
                "result" => {
                    ensure!(
                        completed > 0
                            && proc
                                .0
                                .wait_timeout(Duration::from_secs(10))?
                                .is_some_and(|s| s.success()),
                        "No completed OpenClaw turn"
                    );
                    break serde_json::from_slice(&body)?;
                }
                frame if frame == "chat" || frame.starts_with("chat:") => {
                    let actor = frame.strip_prefix("chat:").unwrap_or(&session);
                    ensure!(Uuid::parse_str(actor).is_ok(), "Invalid session label");
                    let mut chat: V = serde_json::from_slice(&body)?;
                    limits |= if vision {
                        check_document_chat(&chat, true)?
                    } else {
                        check_chat(&chat)?
                    };
                    // Use greedy decoding for structured verification on managed local models.
                    if matches!(role, "validator" | "project")
                        && model.spec["backend"] == "llama-server"
                    {
                        chat["temperature"] = json!(0);
                        if role == "project" {
                            direct_answer(&mut chat);
                            // Project questions have the full input up front. Keep
                            // room for templates that require a reasoning block.
                            if let Some(schema) = &self.project_schema {
                                let fields =
                                    chat.as_object_mut().context("Invalid project input")?;
                                fields.remove("tools");
                                fields.remove("tool_choice");
                                chat["response_format"] =
                                    json!({"type":"json_object","schema":schema});
                            } else {
                                chat["reasoning_budget_tokens"] = json!(48);
                            }
                        }
                    }
                    if role == "project" {
                        ensure!(actor == session, "Unexpected project session");
                        let review = self.review.as_ref().context("Missing project input")?;
                        review.attach(&mut chat, prompt)?;
                        review_input = Some("complete");
                        if let Some(report) = &self.progress {
                            report("inference", "");
                        }
                    } else if let Some(review) = &self.review {
                        review_input = Some(review.prepare(
                            &mut chat,
                            role == "validator" && model.spec["backend"] == "llama-server",
                        )?);
                    }
                    trace.observe(&chat, actor, role == "research");
                    if verify && completed == 0 {
                        probes["analyst"] = self.process()?;
                    }
                    // The extra process grace is for returning results and cleanup.
                    // An inference finishing in that window has no waiting guest.
                    let budget = Duration::from_secs(timeout);
                    let time = chat_budget(role, budget, start.elapsed())?;
                    let requested = Instant::now();
                    // Helper IDs are scoped to the current turn. A repeated
                    // request from the same session keeps the same ordinal.
                    let request = || {
                        turn.request(chat, time, |data, left| {
                            model.chat_with_progress(data, left, self.progress.as_ref())
                        })
                    };
                    let response = match active.as_deref_mut() {
                        Some(marker) if actor != session => {
                            let next = helpers.len() + 1;
                            let number = *helpers.entry(actor.to_owned()).or_insert(next);
                            marker.helper(number, request)
                        }
                        _ => request(),
                    };
                    let (stream, reply) = match response {
                        Err(e) if role == "research" && start.elapsed() >= budget => {
                            return Err(e.context(StudyWindowEnded));
                        }
                        result => result?,
                    };
                    if let Some(report) = &self.progress {
                        report("generated", "");
                    }
                    trace.complete(requested.elapsed());
                    send_frame(&mut pipe, if stream { "stream" } else { "json" }, &reply)?;
                    completed += 1;
                }
                _ => bail!("Invalid OpenShell frame"),
            }
        };
        let returned = chrono::Utc::now();
        model.check()?;
        check_identity(&raw, &session, model.provider(), &model.spec["alias"])?;
        let tools = reported_tools(
            &raw["meta"],
            role == "project" && completed == 1 && review_input == Some("complete"),
        )?;
        ensure!(
            tools
                .iter()
                .all(|v| v.as_str().is_some_and(|v| TOOLS.contains(&v))),
            "OpenClaw reported an unexpected tool in the {role} session"
        );
        ensure!(
            (role == "project" && review_input == Some("complete"))
                || tools.iter().any(|v| v == "read" || v == "exec"),
            "OpenClaw recorded no evidence tool in the {role} session"
        );
        if role == "project" {
            ensure!(
                tools.iter().all(|t| t == "read" || t == "exec"),
                "Unexpected project tool"
            );
        }
        if role == "validator" {
            ensure!(
                tools.iter().all(|t| t == "read"),
                "Unexpected validation design tool"
            );
        }
        if verify {
            probes["analyst"]["seconds"] = json!(start.elapsed().as_secs_f64());
            probes["snapshot"] = self.probe("readonly")?;
            ensure!(
                probes["snapshot"]["write_blocked"] == true,
                "Snapshot writable inside B"
            );
            probes["network"] = self.network()?;
        }
        let mut runtime = json!({"sandbox":self.name,"agent_runtime":if role=="validator" {"openshell-c"} else {"openshell-b"},"model_id":model.spec["id"],"model_alias":model.spec["alias"],"provider":model.provider(),"backend":model.spec["backend"],"fallback_used":false,"tools":tools,"session_id":session,"limits_result_seen":limits});
        if turn.retried {
            runtime["retried_output_limit"] = json!(true);
        }
        if model.spec["region"].is_string() {
            runtime["region"] = model.spec["region"].clone();
        }
        if let Some(status) = review_input {
            runtime["review_input"] = json!(status);
        }
        let queries = std::mem::take(&mut trace.warehouse);
        let mut result = json!({"session":session,"text":draft(&raw),"trace":trace.finish(prompt),"returned_utc":returned.to_rfc3339(),"runtime":runtime,"probes":probes});
        if role == "analyst" && !queries.is_empty() {
            result["warehouse_queries"] = json!(queries);
        }
        Ok(result)
    }
}
// OpenClaw omits the summary on a direct reply. Only a single request with
// host-bound project input can finish without a tool receipt.
fn reported_tools(meta: &V, direct_project: bool) -> Result<&[V]> {
    if direct_project && meta.get("toolSummary").is_none_or(V::is_null) {
        return Ok(&[]);
    }
    Ok(meta["toolSummary"]["tools"]
        .as_array()
        .context("Missing OpenClaw tool report")?)
}

#[test]
fn only_direct_project_replies_allow_an_absent_summary() {
    assert!(reported_tools(&json!({}), true).unwrap().is_empty());
    assert!(reported_tools(&json!({}), false).is_err());
    assert!(reported_tools(&json!({"toolSummary":{"tools":"exec"}}), true).is_err());
    assert_eq!(
        reported_tools(&json!({"toolSummary":{"tools":["exec"]}}), false).unwrap(),
        &[json!("exec")]
    );
}

// Kill a stalled exec on errors and cancellation before disposing the sandbox.
struct Turn(Child);
impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reject_wide_or_stale_policies() {
    let mut p =
        json!({"status":"effective","sandbox":"test","policy":{"version":1,"network_policies":{}}});
    assert!(policy_ok(&p, "test"));
    assert!(!policy_ok(&p, "other"));
    for bad in [V::Null, json!([]), json!({"allow":{}})] {
        p["policy"]["network_policies"] = bad;
        assert!(!policy_ok(&p, "test"));
    }
}

#[test]
fn stop_new_study_requests_before_broker_timeout() {
    let limit = Duration::from_secs(180);
    for elapsed in [175, 180, 181] {
        let error = chat_budget("research", limit, Duration::from_secs(elapsed)).unwrap_err();
        assert!(error.is::<StudyWindowEnded>());
    }
    assert_eq!(
        chat_budget("research", limit, Duration::from_secs(174))
            .unwrap()
            .as_secs(),
        6
    );
    assert_eq!(
        chat_budget("analyst", limit, Duration::from_secs(179))
            .unwrap()
            .as_secs(),
        1
    );
}
