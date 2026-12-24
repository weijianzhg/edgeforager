//! Explicit public queries. Only the provider selection can be changed over loopback.
use anyhow::{Context, Result, ensure};
use clap::Args;
use std::{env, fs, path::Path, process::Command};

const CATALOGUE: &str = include_str!("sources/providers.json");
const FILES: &[(&str, &str)] = &[
    ("providers.json", CATALOGUE),
    ("data_core.py", include_str!("sources/data_core.py")),
    ("economy.py", include_str!("sources/economy.py")),
    ("crypto.py", include_str!("sources/crypto.py")),
    ("global_data.py", include_str!("sources/global_data.py")),
    ("securities.py", include_str!("sources/securities.py")),
    ("predictions.py", include_str!("sources/predictions.py")),
    ("bridge.py", include_str!("sources/bridge.py")),
    ("research.py", include_str!("sources/research.py")),
    ("local_mcp.py", include_str!("sources/local_mcp.py")),
];

#[derive(Args)]
#[command(
    after_help = "Requires Python 3.10 or newer. Try 'edgeforager sources providers' or 'edgeforager sources snapshot recession --save'. Public requests run outside OpenShell. Use public terms only."
)]
pub struct Sources {
    /// setup, providers, topics, snapshot, signal, search, history, smoke or mcp
    #[arg(trailing_var_arg = true, required = true, num_args = 1.., value_name = "COMMAND")]
    args: Vec<String>,
}

impl Sources {
    pub fn run(self) -> Result<()> {
        // Run only files bundled in this binary, never code from the user's profile.
        let dir = crate::home().join("sources");
        let modules = tempfile::tempdir()?;
        for (file, contents) in FILES {
            fs::write(modules.path().join(file), contents)?;
        }
        let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" });
        // The public provider process needs neither the user's model settings nor API tokens.
        child.env_clear();
        for key in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "SYSTEMROOT",
            "TEMP",
            "TMP",
            "TMPDIR",
            "APPDATA",
            "LOCALAPPDATA",
            "LANG",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ] {
            if let Some(value) = env::var_os(key) {
                child.env(key, value);
            }
        }
        let status = child
            .args(["-I", "-S", "-B", "-X", "utf8", "-c",
            "import sys; sys.path.insert(0,sys.argv.pop(1)); from bridge import main; sys.exit(main())"])
            .arg(modules.path())
            .arg(dir)
            .args(self.args)
            .status()
            .context("Install Python 3.10 or newer to run the data providers")?;
        drop(modules);
        if !status.success() {
            std::process::exit(status.code().unwrap_or(1));
        }
        Ok(())
    }
}

/// Both dashboards only display the explicitly saved topic. Never render provider markup.
pub fn section(profile: &Path) -> String {
    let path = profile.join("sources/latest.json");
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    use std::io::Read;
    let Ok(v) = serde_json::from_reader::<_, serde_json::Value>(file.take(512 * 1024)) else {
        return String::new();
    };
    let safe = |v: &serde_json::Value| html_escape::encode_text(crate::strval(v)).into_owned();
    let mut items = String::new();
    for key in ["cards", "derived"] {
        for card in crate::rows(&v[key]).iter().take(80) {
            let line = safe(&card["summary_line"]);
            if !line.is_empty() {
                let flag = if card["stale"].as_bool() == Some(true) {
                    "Older reading · "
                } else {
                    ""
                };
                items.push_str(&format!("<li>{flag}{line}</li>"));
            }
        }
    }
    let gaps = v["unavailable"].as_object().map_or(0, |a| a.len());
    let skipped = crate::rows(&v["skipped"])
        .iter()
        .map(safe)
        .collect::<Vec<_>>()
        .join(", ");
    let disabled = if skipped.is_empty() {
        String::new()
    } else {
        format!("Skipped by your provider settings: {skipped}. ")
    };
    let unavailable = if items.is_empty() {
        "No readings available. "
    } else {
        ""
    };
    format!(
        "<details class=\"source-snapshot\"><summary>Saved market data · {}</summary><p>{unavailable}{disabled}Collected {} · {} unavailable. This snapshot does not refresh automatically.</p><ul>{items}</ul></details>",
        safe(&v["topic"]),
        safe(&v["generated_at"]),
        gaps
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_only_saved_readings_as_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(section(dir.path()).is_empty());
        let path = dir.path().join("sources/latest.json");
        crate::save_json(
            &path,
            &serde_json::json!({"topic":"<script>","cards":[{"stale":true,"summary_line":"<img>"}],"derived":[{"summary_line":"Ratio 1.1"}],"unavailable":{"test":"secret"}}),
        )?;
        let html = section(dir.path());
        assert!(
            html.contains("Older reading")
                && html.contains("Ratio 1.1")
                && html.contains("1 unavailable")
        );
        assert!(!html.contains("<script>") && !html.contains("<img>") && !html.contains("secret"));
        fs::write(&path, "bad")?;
        assert!(section(dir.path()).is_empty());
        Ok(())
    }

    #[test]
    fn settings_preserves_order_presets_and_validation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let token = "tok123";
        let page = settings(dir.path(), token, None)?;
        assert!(page.contains("34 of 34 sources saved"));
        let pred_pos = page
            .find("Prediction markets and research")
            .expect("prediction group");
        let stocks_pos = page
            .find("Stocks, options and filings")
            .expect("stocks group");
        let compute_pos = page.find("Computing costs").expect("compute group");
        assert!(pred_pos < stocks_pos && stocks_pos < compute_pos);

        let rev = |html: &str| {
            html.split("name=\"revision\" value=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };

        // Disable all via preset=none
        let r1 = rev(&page);
        let after_none = settings(
            dir.path(),
            token,
            Some(format!("token={token}&revision={r1}&preset=none").as_bytes()),
        )?;
        assert!(after_none.contains("0 of 34 sources saved"));
        assert!(after_none.contains("Saved on this computer."));

        // Stale revision rejected
        assert!(
            settings(
                dir.path(),
                token,
                Some(format!("token={token}&revision={r1}&preset=all").as_bytes()),
            )
            .is_err()
        );

        // Enable all via preset=all
        let r2 = rev(&after_none);
        let after_all = settings(
            dir.path(),
            token,
            Some(format!("token={token}&revision={r2}&preset=all").as_bytes()),
        )?;
        assert!(after_all.contains("34 of 34 sources saved"));

        // Saving with no provider checkboxes checked saves empty list
        let r3 = rev(&after_all);
        let after_empty = settings(
            dir.path(),
            token,
            Some(format!("token={token}&revision={r3}").as_bytes()),
        )?;
        assert!(after_empty.contains("0 of 34 sources saved"));

        // Reject duplicate provider, unknown provider, wrong token, oversized body
        let r4 = rev(&after_empty);
        assert!(
            settings(
                dir.path(),
                token,
                Some(format!("token={token}&revision={r4}&provider=fred&provider=fred").as_bytes()),
            )
            .is_err()
        );
        assert!(
            settings(
                dir.path(),
                token,
                Some(format!("token={token}&revision={r4}&provider=nope").as_bytes()),
            )
            .is_err()
        );
        assert!(
            settings(
                dir.path(),
                token,
                Some(format!("token=bad&revision={r4}&provider=fred").as_bytes()),
            )
            .is_err()
        );
        assert!(settings(dir.path(), token, Some(&vec![b'a'; 4097])).is_err());

        // Corrupted providers.json fails cleanly
        fs::write(dir.path().join("sources/providers.json"), "not-json")?;
        assert!(settings(dir.path(), token, None).is_err());
        Ok(())
    }
}

type OrderedEntries = Vec<(String, String)>;
type Groups = Vec<(String, OrderedEntries)>;

fn parse_groups(json: &str) -> Result<Groups> {
    struct EntryMap;
    impl<'de> serde::de::DeserializeSeed<'de> for EntryMap {
        type Value = OrderedEntries;
        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> std::result::Result<Self::Value, D::Error> {
            struct V;
            impl<'de> serde::de::Visitor<'de> for V {
                type Value = OrderedEntries;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("provider map")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> std::result::Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some((k, v)) = map.next_entry()? {
                        out.push((k, v));
                    }
                    Ok(out)
                }
            }
            deserializer.deserialize_map(V)
        }
    }

    struct GroupMap;
    impl<'de> serde::de::Visitor<'de> for GroupMap {
        type Value = Groups;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("provider groups")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(group) = map.next_key()? {
                let entries = map.next_value_seed(EntryMap)?;
                out.push((group, entries));
            }
            Ok(out)
        }
    }

    let mut de = serde_json::Deserializer::from_str(json);
    Ok(serde::Deserializer::deserialize_map(&mut de, GroupMap)?)
}

pub fn settings(profile: &Path, token: &str, input: Option<&[u8]>) -> Result<String> {
    let groups = parse_groups(CATALOGUE)?;
    let all: Vec<_> = groups
        .iter()
        .flat_map(|(_, items)| items.iter().map(|(id, _)| id.clone()))
        .collect();
    let path = profile.join("sources/providers.json");
    let mut chosen: Vec<String> = if path.try_exists()? {
        serde_json::from_value(crate::read_json(&path)?)?
    } else {
        all.clone()
    };
    let revision = |ids: &[String]| crate::digest(ids.join(","));
    let mut notice = "";
    if let Some(body) = input {
        ensure!(body.len() <= 4096, "Settings too large");
        let mut ids = Vec::new();
        let mut preset = None;
        let mut verified = false;
        let mut current = false;
        for (name, value) in url::form_urlencoded::parse(body) {
            match name.as_ref() {
                "token" if value == token && !verified => verified = true,
                "revision" if !current && value == revision(&chosen) => current = true,
                "preset" if preset.is_none() && matches!(value.as_ref(), "all" | "none") => {
                    preset = Some(value)
                }
                "provider"
                    if all.iter().any(|x| x == &value)
                        && !ids.iter().any(|x: &String| x == &value) =>
                {
                    ids.push(value.into_owned())
                }
                _ => anyhow::bail!("Invalid or outdated settings. Reload the page."),
            }
        }
        ensure!(verified && current, "Invalid settings request");
        chosen = match preset.as_deref() {
            Some("all") => all.clone(),
            Some("none") => Vec::new(),
            _ => ids,
        };
        crate::save_json(&path, &serde_json::json!(chosen))?;
        notice = "Saved on this computer. ";
    }
    let mut fields = String::new();
    for (group, items) in groups {
        let group = html_escape::encode_text(&group);
        fields += &format!("<fieldset><legend>{group}</legend><div>");
        for (id, label) in items {
            let checked = if chosen.contains(&id) { " checked" } else { "" };
            let attr_id = html_escape::encode_double_quoted_attribute(&id);
            let label = html_escape::encode_text(&label);
            fields += &format!(
                r#"<label><input type="checkbox" name="provider" value="{attr_id}"{checked}>{label}</label>"#
            );
        }
        fields += "</div></fieldset>";
    }
    let attr_token = html_escape::encode_double_quoted_attribute(token);
    Ok(format!(
        include_str!("web/providers.html"),
        fields = fields,
        token = attr_token,
        revision = revision(&chosen),
        notice = notice,
        selected = chosen.len(),
        total = all.len()
    ))
}
