//! Exercise the native package and dashboard without credentials or a public feed.
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};

// Serialize tests in this binary so concurrent `Command` forks on Linux cannot
// inherit an open write fd from `fs::copy`/`fs::write` and trigger `ETXTBSY`.
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn install_and_setup_are_separate() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let exe = format!("edgeforager{}", std::env::consts::EXE_SUFFIX);
    #[cfg(windows)]
    let (installer, setup, dest) = ("Install.cmd", "Setup.cmd", "Programs/EdgeForager");
    #[cfg(unix)]
    let (installer, setup, dest) = ("install.sh", "setup.sh", ".local/share/edgeforager");
    fs::copy(installer, path.join(installer))?;
    fs::copy(setup, path.join(setup))?;
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_edgeforager"));
    let search = std::env::join_paths(
        [path.to_owned(), binary.parent().unwrap().to_owned()]
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )?;
    let launch = |file: &str| {
        let mut cmd = Command::new(path.join(file));
        cmd.current_dir(path)
            .env("HOME", path)
            .env("CI", "1")
            .env("LOCALAPPDATA", path)
            .env("EDGEFORAGER_HOME", path)
            .env("PATH", &search);
        cmd
    };
    assert!(!launch(setup).output()?.status.success());
    // An incomplete package must not pick up another copy from PATH.
    assert!(!launch(installer).output()?.status.success());
    assert!(!path.join(dest).join(&exe).exists());
    fs::copy(binary, path.join(&exe))?;
    let installed = launch(installer).output()?;
    assert!(installed.status.success(), "{installed:?}");
    assert!(!String::from_utf8_lossy(&installed.stderr).contains("OpenClaw"));
    assert!(!path.join("live-session.json").exists());
    assert!(!path.join("live.json").exists());
    let program = path.join(dest).join(exe);
    let desktop = || {
        let mut cli = Command::new(&program);
        cli.current_dir(path)
            .env("PATH", path)
            .env("HOME", path)
            .env("EDGEFORAGER_HOME", path);
        cli
    };
    let live = || {
        let mut cli = desktop();
        cli.arg("live");
        cli
    };
    #[cfg(analyst_host)]
    for args in [
        &["setup", "--help"][..],
        &["dashboard", "--help"],
        &["run", "--help"],
        &["watch", "--help"],
        &["alerts", "pair", "--help"],
        &["alerts", "test", "--help"],
    ] {
        let out = desktop().args(args).output()?;
        assert!(out.status.success(), "{args:?}: {out:?}");
        if args[0] == "setup" {
            assert!(String::from_utf8_lossy(&out.stdout).contains("--alerts-only"));
        }
    }
    #[cfg(analyst_host)]
    {
        let out = launch(setup).arg("--help").output()?;
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("--alerts-only"),
            "{out:?}"
        );
    }
    let missing = live().arg("--setup").output()?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("docs.openclaw.ai/install"));

    fs::write(
        path.join("routes.json"),
        r#"{"models":[
        {"key":"loop/test","input":"text","local":true,"available":true},
        {"key":"demo/example","input":"text","local":false,"available":true,"tags":["default"]}
    ]}"#,
    )?;
    fs::write(
        path.join("fallbacks.json"),
        r#"{"fallbacks":["other/model"]}"#,
    )?;
    #[cfg(windows)]
    fs::write(
        path.join("openclaw.cmd"),
        r#"@echo off
if "%~1 %~2 %~3"=="models list --json" type routes.json
if "%~1 %~2 %~3"=="models fallbacks list" type fallbacks.json
if "%~1 %~2 %~3"=="configure --section model" echo wizard>configured
"#,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stub = path.join("openclaw");
        fs::write(
            &stub,
            r#"#!/bin/sh
case "$*" in
'models list --json') /bin/cat routes.json ;;
'models fallbacks list --json') /bin/cat fallbacks.json ;;
'configure --section model') echo wizard >configured ;;
esac
"#,
        )?;
        fs::set_permissions(stub, fs::Permissions::from_mode(0o700))?;
    }
    let check = live().arg("--check").output()?;
    assert!(check.status.success(), "{check:?}");
    let check_err = String::from_utf8_lossy(&check.stderr);
    assert!(check_err.contains("System"), "{check_err}");
    assert!(check_err.contains("Hardware"), "{check_err}");
    assert!(check_err.contains("Recommended"), "{check_err}");
    assert!(check_err.contains("demo/example (hosted)"), "{check_err}");
    for (input, expected, hosted, configured) in [
        ("1\nNVDA\nn\n", "demo/example", true, false),
        ("2\nNVDA\nn\n", "loop/test", false, false),
        (
            "loop/test\nNVDA\nn\n",
            "Yahoo Finance receives NVDA",
            false,
            false,
        ),
        ("a\ny\n2\nNVDA\nn\n", "loop/test", false, true),
        ("a\nn\n\nNVDA\nn\n", "demo/example", true, false),
        (
            "2\nAAPL\nb\n1\nn\n",
            "Yahoo Finance receives AAPL",
            true,
            false,
        ),
        (
            "r\n2\n???\nmsft\nn\n",
            "Yahoo Finance receives MSFT",
            false,
            false,
        ),
        // Invalid input re-prompts gracefully instead of aborting the wizard.
        ("9\n1\nNVDA\nn\n", "Choose a listed option", true, false),
    ] {
        let mut child = live()
            .arg("--setup")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(input.as_bytes())?;
        let result = child.wait_with_output()?;
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success()
                && err.contains("Setup cancelled")
                && !err.contains("Error:")
                && err.contains(expected),
            "{result:?}"
        );
        assert!(
            !err.contains('\x1b'),
            "unexpected terminal styles in redirected output"
        );
        assert!(err.contains("1 of 3") && err.contains("2 of 3"));
        assert!(!err.contains("3 of 3") && !err.contains("Polymarket"));
        let review = err.rsplit_once("2 of 3").unwrap().1;
        let destination = if hosted {
            "demo/example  ·  hosted"
        } else {
            "loop/test  ·  local"
        };
        assert!(review.contains(destination), "{review}");
        assert_eq!(
            review.contains("Hosted inference may incur charges"),
            hosted
        );
        assert_eq!(path.join("configured").exists(), configured);
        if configured {
            fs::remove_file(path.join("configured"))?;
        }
    }
    let check = live().arg("--check").output()?;
    assert!(check.status.success(), "{check:?}");
    assert!(!path.join("live.json").exists());
    // `live setup` subcommand works identically to `live --setup` and accepts `q` to cancel.
    let mut subcmd = live()
        .arg("setup")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    subcmd.stdin.take().unwrap().write_all(b"q\n")?;
    let cancelled = subcmd.wait_with_output()?;
    assert!(!cancelled.status.success());
    assert!(
        String::from_utf8_lossy(&cancelled.stderr).contains("Setup cancelled"),
        "{cancelled:?}"
    );
    let wizard = |input: &str| -> anyhow::Result<String> {
        let mut child = live()
            .arg("--setup")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(input.as_bytes())?;
        let result = child.wait_with_output()?;
        assert!(!result.status.success());
        Ok(String::from_utf8(result.stderr)?)
    };
    // The fallback policy blocks the call before any network request. Let the
    // user switch models without repeating their ticker or enabling the watch.
    let blocked_setup = wizard("2\naapl\ny\nb\n1\nn\n")?;
    assert!(blocked_setup.contains("model fallbacks"), "{blocked_setup}");
    assert_eq!(
        blocked_setup.matches("Yahoo Finance receives AAPL").count(),
        2
    );
    assert_eq!(blocked_setup.matches("Public ticker").count(), 1);
    assert!(blocked_setup.contains("Hosted inference may incur charges"));
    assert!(!blocked_setup.contains("Polymarket") && !blocked_setup.contains("Fetching"));
    for catalog in [
        r#"{"models":[]}"#,
        r#"{"models":[{"key":"loop/test","local":true,"available":false,"input":"text"}]}"#,
        r#"{"models":[{"key":"loop/test","local":null,"available":null,"input":"text"}]}"#,
    ] {
        fs::write(path.join("routes.json"), catalog)?;
        let empty = wizard("a\ny\nr\nq\n")?;
        assert!(empty.contains("Add a model in OpenClaw") && empty.contains("Refresh"));
        assert_eq!(empty.matches("No text models").count(), 3, "{empty}");
        assert!(!empty.contains("loop/test") && !empty.contains("model number [1]"));
        fs::remove_file(path.join("configured"))?;
    }
    fs::write(path.join("routes.json"), "invalid response")?;
    let unreadable = wizard("r\nq\n")?;
    assert_eq!(
        unreadable.matches("Couldn't read the model list").count(),
        2
    );
    // Restore routes.json for the fallback test below.
    fs::write(
        path.join("routes.json"),
        r#"{"models":[
        {"key":"loop/test","input":"text","local":true,"available":true},
        {"key":"demo/example","input":"text","local":false,"available":true,"tags":["default"]}
    ]}"#,
    )?;
    fs::write(
        path.join("live.json"),
        r#"{"model":"loop/test","symbol":"NVDA"}"#,
    )?;
    let run = live().output()?;
    assert!(
        !run.status.success() && String::from_utf8_lossy(&run.stderr).contains("fallback models"),
        "{run:?}"
    );
    fs::remove_file(path.join("live.json"))?;
    let blocked = live()
        .args(["--model", "demo/example", "--allow-hosted"])
        .output()?;
    assert!(!blocked.status.success());
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("fallback models"),
        "{blocked:?}"
    );
    assert!(!path.join("live.json").exists());
    assert!(!path.join("live-session.json").exists());
    assert!(!path.join("profile.json").exists());
    assert!(!live().arg("--allow-hosted").output()?.status.success());
    // Opening the desktop should preserve a paused watch and return the same private link.
    fs::write(
        path.join("live.json"),
        r#"{"model":"loop/test","symbol":"NVDA","analysis":"example","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#,
    )?;
    let starter = path.join("live-starter.json");
    let paused = r#"{"name":"Demo","enabled":false,"minutes":10,"news":false,"revision":"test"}"#;
    fs::write(&starter, paused)?;
    let dashboard = live().arg("start").output()?;
    assert_eq!(fs::read_to_string(&starter)?, paused);
    let status = desktop().args(["live", "status"]).output()?;
    let stop = desktop().args(["live", "stop"]).output()?;
    assert!(
        dashboard.status.success() && status.status.success() && stop.status.success(),
        "{dashboard:?} {status:?} {stop:?}"
    );
    assert_eq!(dashboard.stdout, status.stdout);
    Ok(())
}

#[test]
fn dashboard_survives_cli_exit_and_serves_only_its_private_link() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let live = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env("EDGEFORAGER_HOME", dir.path())
            .args(["live", action])
            .output()
    };
    assert!(!live("start")?.status.success());
    let report = dir.path().join("live.json");
    let original = r#"{"model":"loop/test","symbol":"NVDA","analysis":"<script>bad</script>","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#;
    fs::write(&report, r#"{"analysis":"incomplete"}"#)?;
    assert!(!live("start")?.status.success());
    fs::write(&report, original)?;
    let start = live("start")?;
    assert!(start.status.success(), "{start:?}");
    assert_eq!(start.stdout, live("status")?.stdout);
    assert_eq!(start.stdout, live("start")?.stdout);
    let url = url::Url::parse(std::str::from_utf8(&start.stdout)?.trim())?;
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let host = format!("127.0.0.1:{}", url.port().unwrap());
    let fetch = |method: &str, path: &str, hostname: &str| -> anyhow::Result<String> {
        let mut socket = TcpStream::connect(&host)?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        write!(
            socket,
            "{method} {path} HTTP/1.0\r\nHost: {hostname}\r\nConnection: close\r\n\r\n"
        )?;
        let mut body = String::new();
        socket.read_to_string(&mut body)?;
        Ok(body)
    };
    fs::create_dir_all(dir.path().join("sources"))?;
    fs::write(
        dir.path().join("sources/latest.json"),
        r#"{"topic":"gold","cards":[{"summary_line":"Gold & silver <sample>"}]}"#,
    )?;
    let page = fetch("GET", url.path(), &host)?;
    assert!(page.contains("Gold &amp; silver &lt;sample&gt;"));
    let providers = format!("{}providers", url.path());
    let choices = fetch("GET", &providers, &host)?;
    assert_eq!(choices.matches(r#"type="checkbox""#).count(), 34);
    let field = |key: &str| {
        choices
            .split(&format!(r#"name="{key}" value=""#))
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    };
    let post = |origin: &str, token: &str, choice: &str| -> anyhow::Result<String> {
        let input = format!("token={token}&revision={}&{choice}", field("revision"));
        let mut socket = TcpStream::connect(&host)?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        write!(
            socket,
            "POST {providers} HTTP/1.0\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{input}",
            input.len()
        )?;
        let mut result = String::new();
        socket.read_to_string(&mut result)?;
        Ok(result)
    };
    let origin = format!("http://{host}");
    assert!(post("https://example.org", &field("token"), "preset=none")?.contains("404"));
    assert!(post(&origin, "wrong", "preset=none")?.contains("400"));
    assert!(!dir.path().join("sources/providers.json").exists());
    assert!(
        post(&origin, &field("token"), "provider=fred&provider=bis")?
            .contains("2 of 34 sources saved")
    );
    assert!(fetch("GET", &providers, &host)?.contains("2 of 34 sources saved"));
    assert!(post(&origin, &field("token"), "preset=all")?.contains("400"));
    assert!(page.contains("NVDA") && page.contains("loop/test"));
    assert!(page.contains("&lt;script&gt;") && !page.contains("<script>"));
    assert!(fetch("GET", "/", &host)?.contains("404"));
    assert!(fetch("GET", url.path(), "example.org")?.contains("404"));
    assert!(fetch("POST", url.path(), &host)?.contains("404"));
    // An unreadable report must not kill the listener or render invalid fields.
    for invalid in ["{".to_owned(), original.replace("42", r#""<script>""#)] {
        fs::write(&report, invalid)?;
        let error = fetch("GET", url.path(), &host)?;
        assert!(error.starts_with("HTTP/1.0 503") || error.starts_with("HTTP/1.1 503"));
        assert!(!error.contains("<script>"));
    }
    fs::write(&report, original)?;
    assert!(fetch("GET", url.path(), &host)?.contains("NVDA"));
    assert_eq!(live("status")?.stdout, start.stdout);
    assert!(live("stop")?.status.success());
    assert!(!live("status")?.status.success());
    assert!(TcpStream::connect(&host).is_err());

    // A bookmark must survive an immediate restart and a reconfigured report.
    assert_eq!(live("start")?.stdout, start.stdout);
    fs::write(
        &report,
        r#"{"model":"loop/test","symbol":"AAPL","analysis":"New answer","quote":{"symbol":"AAPL","price":57,"previous_close":55.88,"change_pct":2}}"#,
    )?;
    assert!(fetch("GET", url.path(), &host)?.contains("AAPL"));
    assert!(live("stop")?.status.success());

    // Simulate the sign-in launcher with a saved session from before the
    // clean shutdown flag existed. No prior process or OpenClaw is needed.
    let file = dir.path().join("live-session.json");
    let mut prior: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    prior.as_object_mut().unwrap().remove("stopped");
    fs::write(&file, serde_json::to_vec(&prior)?)?;
    let mut login = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .args(["live", "serve"])
        .current_dir(dir.path())
        .spawn()?;
    for _ in 0..80 {
        if live("status")?.status.success() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(live("status")?.stdout, start.stdout);
    assert!(fetch("GET", url.path(), &host)?.contains("loop/test"));
    assert!(live("stop")?.status.success());
    assert!(login.wait()?.success());

    // Fail closed if another app owns the port, then reuse the same link.
    let busy = TcpListener::bind(&host)?;
    let blocked = live("start")?;
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("saved port"));
    assert!(blocked.stdout.is_empty());
    drop(busy);
    assert_eq!(live("start")?.stdout, start.stdout);
    assert!(live("stop")?.status.success());
    Ok(())
}

#[test]
fn startup_is_opt_in_and_reversible_for_this_user() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let profile = root.join("Saved & private");
    fs::create_dir(&profile)?;
    #[cfg(target_os = "linux")]
    let item = root.join("autostart/edgeforager-live.desktop");
    #[cfg(target_os = "macos")]
    let item = root.join("Library/LaunchAgents/io.edgeforager.live.plist");
    #[cfg(windows)]
    let item = root.join(r"Microsoft\Windows\Start Menu\Programs\Startup\EdgeForager Live.lnk");
    let program = env!("CARGO_BIN_EXE_edgeforager");
    let startup = |setting: &str| {
        Command::new(program)
            .env("HOME", root)
            .env("APPDATA", root)
            .env("XDG_CONFIG_HOME", root)
            .env("EDGEFORAGER_HOME", &profile)
            .args(["live", "autostart", setting])
            .output()
    };
    assert!(!startup("on")?.status.success());
    assert!(!item.exists());
    let saved = profile.join("live.json");
    let report = r#"{"model":"loop/test","symbol":"NVDA","analysis":"example","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#;
    fs::write(&saved, report)?;
    for setting in ["status", "on", "on", "status", "off", "off", "status"] {
        let before = item.exists();
        let result = startup(setting)?;
        assert!(result.status.success(), "{result:?}");
        let enabled = setting == "on" || setting == "status" && before;
        assert_eq!(item.is_file(), enabled);
        assert!(
            String::from_utf8_lossy(&result.stdout)
                .trim()
                .ends_with(if enabled { "on" } else { "off" })
        );
        if !enabled || before {
            continue;
        }

        #[cfg(target_os = "linux")]
        {
            let desktop = fs::read_to_string(&item)?;
            assert!(desktop.contains(&format!("Path={}\n", profile.display())));
            assert!(desktop.contains(&format!("Exec=\"{program}\" live serve\n")));
        }
        #[cfg(target_os = "macos")]
        {
            assert!(
                Command::new("plutil")
                    .arg("-lint")
                    .arg(&item)
                    .status()?
                    .success()
            );
            let plist = fs::read_to_string(&item)?;
            let doc = roxmltree::Document::parse(&plist)?;
            let values: Vec<_> = doc
                .descendants()
                .filter(|n| n.has_tag_name("string"))
                .filter_map(|n| n.text())
                .collect();
            assert_eq!(
                values,
                [
                    "io.edgeforager.live",
                    program,
                    "live",
                    "serve",
                    profile.to_str().unwrap()
                ]
            );
            assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        }
        #[cfg(windows)]
        assert!(Command::new("powershell.exe")
            .env("EF_LINK",&item).env("EF_PROFILE",&profile).env("EF_PROGRAM",program)
            .args(["-NoProfile","-NonInteractive","-Command",r#"
                $link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:EF_LINK)
                if ($link.TargetPath -ne $env:EF_PROGRAM -or $link.WorkingDirectory -ne $env:EF_PROFILE -or $link.Arguments -ne 'live serve') { exit 1 }
            "#]).status()?.success());
    }
    assert_eq!(fs::read_to_string(saved)?, report);
    assert!(!profile.join("live-session.json").exists());
    Ok(())
}

#[test]
fn maintenance_only_manages_the_installed_copy() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let source = std::path::Path::new(env!("CARGO_BIN_EXE_edgeforager"));
    #[cfg(unix)]
    let exe = root.join(".local/share/edgeforager/edgeforager");
    #[cfg(windows)]
    let exe = root.join("Programs/EdgeForager/edgeforager.exe");
    let profile = root.join("Saved data");
    let launch = |program: &std::path::Path| {
        let mut cmd = Command::new(program);
        cmd.env("HOME", root)
            .env("APPDATA", root)
            .env("LOCALAPPDATA", root)
            .env("XDG_CONFIG_HOME", root)
            .env("EDGEFORAGER_HOME", &profile);
        cmd
    };
    fs::create_dir_all(exe.parent().unwrap())?;
    fs::copy(source, &exe)?;
    for action in ["upgrade", "uninstall"] {
        let out = launch(source).arg(action).output()?;
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("installed app"));
    }
    assert!(exe.exists() && !profile.exists());
    fs::create_dir(&profile)?;
    let saved = profile.join("live.json");
    let report = r#"{"model":"loop/test","symbol":"NVDA","analysis":"example","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#;
    fs::write(&saved, report)?;
    #[cfg(windows)]
    let startup = launch(&exe).args(["live", "autostart", "on"]).output()?;
    #[cfg(unix)]
    let legacy = root.join(".local/share/edgeforager-live/edgeforager");
    #[cfg(unix)]
    let startup = {
        // Exercise a sign-in entry that still names the previous installation.
        fs::create_dir_all(legacy.parent().unwrap())?;
        fs::rename(&exe, &legacy)?;
        launch(&legacy).args(["live", "autostart", "on"]).output()?
    };
    assert!(startup.status.success(), "{startup:?}");
    let other = exe.with_file_name("keep.txt");
    fs::write(&other, "mine")?;
    #[cfg(unix)]
    {
        let installer = root.join("install.sh");
        fs::copy("install.sh", &installer)?;
        let package = root.join("edgeforager");
        fs::write(&package, "damaged")?;
        assert!(
            !launch(&installer)
                .arg("--upgrade")
                .output()?
                .status
                .success()
        );
        assert!(launch(&legacy).arg("--version").output()?.status.success());
        assert!(!legacy.is_symlink() && !exe.exists());
        fs::copy(source, &package)?;
        let out = launch(&installer).arg("--upgrade").output()?;
        assert!(out.status.success(), "{out:?}");
        assert!(legacy.is_symlink());
        assert_eq!(legacy.canonicalize()?, exe.canonicalize()?);
        let status = launch(&legacy)
            .args(["live", "autostart", "status"])
            .output()?;
        assert!(
            String::from_utf8_lossy(&status.stdout)
                .trim()
                .ends_with("on")
        );
        for _ in 0..2 {
            let out = launch(&installer).arg("--uninstall").output()?;
            assert!(out.status.success(), "{out:?}");
        }
        assert!(!legacy.is_symlink() && !legacy.exists());
    }
    #[cfg(windows)]
    {
        let out = launch(&exe).arg("uninstall").output()?;
        assert!(out.status.success(), "{out:?}");
    }
    assert!(!exe.exists());
    assert!(source.is_file());
    assert_eq!(fs::read_to_string(other)?, "mine");
    assert_eq!(fs::read_to_string(saved)?, report);
    let status = launch(source)
        .args(["live", "autostart", "status"])
        .output()?;
    assert!(
        String::from_utf8_lossy(&status.stdout)
            .trim()
            .ends_with("off")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn mac_source_install_checks_cargo_before_opening_the_manifest() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let bin = root.join(".cargo/bin");
    let stable = root.join("stable");
    fs::create_dir_all(&bin)?;
    fs::create_dir(&stable)?;
    fs::copy("install.sh", root.join("install.sh"))?;
    fs::write(root.join("Cargo.toml"), "[package]\nedition = \"2024\"\n")?;
    let stub = |path, body: &str| -> anyhow::Result<()> {
        fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    };
    stub(
        bin.join("uname"),
        "case $1 in -s) echo Darwin;; -m) echo arm64;; esac",
    )?;
    fs::create_dir(root.join("deploy"))?;
    fs::copy(
        "deploy/macos-analyst.sh",
        root.join("deploy/macos-analyst.sh"),
    )?;
    for tool in ["cargo-zigbuild", "greadlink", "gtimeout", "cmake"] {
        stub(bin.join(tool), "exit 0")?;
    }
    stub(bin.join("rustc"), "echo rustc 1.94.1")?;
    stub(
        bin.join("cargo"),
        r#"
if [ "$1" = --version ]; then echo cargo 1.74.0; exit 0; fi
touch "$HOME/wrong-cargo"
exit 1"#,
    )?;
    stub(bin.join("rustup"), "exit 1")?;
    let install = |path: &std::ffi::OsStr| {
        Command::new(root.join("install.sh"))
            .env_clear()
            .env("HOME", root)
            .env("PATH", path)
            .output()
    };
    let path = std::env::join_paths([
        bin.as_path(),
        std::path::Path::new("/usr/bin"),
        std::path::Path::new("/bin"),
    ])?;
    let failure = install(&path)?;
    let error = String::from_utf8_lossy(&failure.stderr);
    assert!(!failure.status.success());
    for hint in [
        "1.94.1",
        "cargo 1.74.0",
        "rustup update stable",
        "brew upgrade rust",
    ] {
        assert!(error.contains(hint), "{error}");
    }
    assert!(!root.join("wrong-cargo").exists());
    stub(stable.join("rustc"), "echo rustc 1.94.1")?;
    stub(
        stable.join("cargo"),
        r#"
if [ "$1" = --version ]; then echo cargo 1.94.1; exit 0; fi
if [ "$1" = zigbuild ]; then
  mkdir -p target/aarch64-unknown-linux-gnu/release
  touch target/aarch64-unknown-linux-gnu/release/edgeforager
  exit 0
fi
[ -f "$EDGEFORAGER_GUEST_BIN" ] || exit 1
[ "$*" = 'build --locked --release --features macos-analyst --target-dir target/macos-analyst --bin edgeforager' ] || exit 1
mkdir -p target/macos-analyst/release
printf '%s\n' '#!/bin/sh' 'echo edgeforager 0.3.0' > target/macos-analyst/release/edgeforager
chmod +x target/macos-analyst/release/edgeforager"#,
    )?;
    // An old ~/.cargo/bin must not hide a working Homebrew pair on PATH.
    let preferred =
        std::env::join_paths(std::iter::once(stable.clone()).chain(std::env::split_paths(&path)))?;
    let selected = install(&preferred)?;
    assert!(selected.status.success(), "{selected:?}");
    // A Git checkout always builds, including this second install via rustup.
    fs::create_dir(root.join(".git"))?;
    stub(bin.join("rustup"), r#"echo "$HOME/stable/cargo""#)?;
    let success = install(&path)?;
    assert!(success.status.success(), "{success:?}");
    assert!(root.join(".local/share/edgeforager/edgeforager").is_file());
    assert!(!root.join("wrong-cargo").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn maintenance_refuses_linked_directories_and_unrelated_programs() -> anyhow::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let share = home.join(".local/share");
    let standalone = home.join("edgeforager");
    let installer = home.join("install.sh");
    fs::create_dir_all(&share)?;
    fs::copy(env!("CARGO_BIN_EXE_edgeforager"), &standalone)?;
    fs::copy("install.sh", &installer)?;
    let run = |program: &std::path::Path, action: &str| {
        Command::new(program)
            .env("HOME", home)
            .env("EDGEFORAGER_HOME", home.join("profile"))
            .env("XDG_CONFIG_HOME", home)
            .arg(action)
            .output()
    };
    let link = share.join("edgeforager");
    symlink(home, &link)?;
    for action in ["uninstall", "upgrade"] {
        let result = run(&standalone, action)?;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("installed app"));
        assert!(standalone.is_file());
    }
    fs::remove_file(link)?;
    let other = share.join("edgeforager-live/edgeforager");
    fs::create_dir_all(other.parent().unwrap())?;
    let script = "#!/bin/sh\ncase $1 in --version) echo other;; live) exit 0;; *) exit 1;; esac\n";
    fs::write(&other, script)?;
    fs::set_permissions(&other, fs::Permissions::from_mode(0o700))?;
    for action in ["--uninstall", "--upgrade"] {
        let result = run(&installer, action)?;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Cannot identify"));
        assert_eq!(fs::read_to_string(&other)?, script);
    }
    assert!(!home.join("profile").exists());
    Ok(())
}
