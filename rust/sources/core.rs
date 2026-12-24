//! Transport, input validation, dated observations, and provider settings for public data commands.
use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, SecondsFormat, Utc};
use flate2::read::GzDecoder;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};
use url::Url;

pub const CATALOGUE: &str = include_str!("providers.json");
pub const DEFAULT_UA: &str = "EdgeForager/0.3 (https://github.com/weijianzhg/edgeforager)";
pub const CLIENT_UA: &str =
    "Mozilla/5.0 (compatible; EdgeForager/0.3; https://github.com/weijianzhg/edgeforager)";
pub const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/132.0.0.0 Safari/537.36";

pub const DEFAULT_LIMIT: usize = 24_000_000;

#[derive(Debug, Clone)]
pub struct HttpError {
    pub code: u16,
    pub url: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP Error {} for {}", self.code, self.url)
    }
}

impl std::error::Error for HttpError {}

pub fn is_http_status(err: &anyhow::Error, codes: &[u16]) -> bool {
    err.downcast_ref::<HttpError>()
        .is_some_and(|e| codes.contains(&e.code))
}

#[derive(Default, Clone)]
pub struct RequestOpts<'a> {
    pub query: Vec<(String, String)>,
    pub body: Option<V>,
    pub headers: Vec<(&'a str, &'a str)>,
    pub limit: Option<usize>,
    pub prefix: bool,
}

pub trait Http: Send + Sync {
    fn read(&self, url: &str, opts: &RequestOpts<'_>) -> Result<Vec<u8>>;
}

pub fn build_url(base: &str, query: &[(String, String)]) -> Result<String> {
    ensure!(base.starts_with("https://"), "HTTPS required");
    if query.is_empty() {
        return Ok(base.to_owned());
    }
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in query {
        ser.append_pair(k, v);
    }
    let sep = if base.contains('?') { '&' } else { '?' };
    Ok(format!("{base}{sep}{}", ser.finish()))
}

pub fn check_same_host_redirect(current: &Url, location: &str) -> Result<Url> {
    let next = current.join(location).context("Invalid redirect URL")?;
    ensure!(
        next.scheme() == current.scheme()
            && next.host_str() == current.host_str()
            && next.port_or_known_default() == current.port_or_known_default(),
        "Redirect outside provider blocked"
    );
    Ok(next)
}

#[cfg(not(target_os = "linux"))]
fn build_tls_config() -> Result<Arc<ClientConfig>> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Ok(Arc::new(
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

#[cfg(target_os = "linux")]
fn build_tls_config() -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    let file = std::fs::File::open(
        std::env::var("SSL_CERT_FILE")
            .unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".into()),
    )?;
    for cert in rustls_pemfile::certs(&mut BufReader::new(file)) {
        roots.add(cert?)?;
    }
    Ok(Arc::new(
        ClientConfig::builder_with_provider(
            Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
        )
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth(),
    ))
}

fn tls_config() -> Result<Arc<ClientConfig>> {
    static TLS: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(cfg) = TLS.get() {
        return Ok(cfg.clone());
    }
    let cfg = build_tls_config()?;
    let _ = TLS.set(cfg.clone());
    Ok(cfg)
}

fn connect_with_timeout(host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
    let deadline = std::time::Instant::now() + timeout;
    let mut last_err = None;
    for addr in (host, port).to_socket_addrs()? {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&addr, remaining) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow!("Timed out connecting to {host}:{port}")))
}

pub struct RealHttp;

impl RealHttp {
    fn single_request(
        &self,
        initial_url: &str,
        body_bytes: Option<&[u8]>,
        headers: &[(&str, &str)],
        limit: usize,
        prefix: bool,
    ) -> Result<Vec<u8>> {
        let cfg = tls_config()?;
        let mut current = Url::parse(initial_url).context("Invalid URL")?;
        let mut method = if body_bytes.is_some() { "POST" } else { "GET" };
        let mut payload = body_bytes;

        for _ in 0..6 {
            ensure!(current.scheme() == "https", "HTTPS required");
            let host = current.host_str().context("Missing host")?.to_owned();
            let port = current.port_or_known_default().unwrap_or(443);
            let host_header = if port == 443 {
                host.clone()
            } else {
                format!("{host}:{port}")
            };
            let mut path = current.path().to_owned();
            if path.is_empty() {
                path.push('/');
            }
            if let Some(q) = current.query() {
                path.push('?');
                path.push_str(q);
            }

            let mut ua = DEFAULT_UA;
            let mut accept = "*/*";
            let mut extra = String::new();
            for &(k, v) in headers {
                if k.eq_ignore_ascii_case("user-agent") {
                    ua = v;
                } else if k.eq_ignore_ascii_case("accept") {
                    accept = v;
                } else if !k.eq_ignore_ascii_case("host")
                    && !k.eq_ignore_ascii_case("connection")
                    && !k.eq_ignore_ascii_case("content-length")
                {
                    extra.push_str(&format!("{k}: {v}\r\n"));
                }
            }
            if let Some(b) = payload {
                extra.push_str(&format!(
                    "Content-Type: application/json\r\nContent-Length: {}\r\n",
                    b.len()
                ));
            }
            let head = format!(
                "{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: {ua}\r\nAccept: {accept}\r\nAccept-Encoding: identity\r\nConnection: close\r\n{extra}\r\n"
            );

            let socket = connect_with_timeout(&host, port, Duration::from_secs(14))?;
            let timeout = Some(Duration::from_secs(14));
            socket.set_read_timeout(timeout)?;
            socket.set_write_timeout(timeout)?;
            let server_name: rustls::pki_types::ServerName<'static> = host
                .clone()
                .try_into()
                .map_err(|_| anyhow!("Invalid DNS host"))?;
            let mut stream =
                StreamOwned::new(ClientConnection::new(cfg.clone(), server_name)?, socket);
            stream.write_all(head.as_bytes())?;
            if let Some(b) = payload {
                stream.write_all(b)?;
            }
            stream.flush()?;

            let mut input = BufReader::new(stream);
            let mut raw_headers = Vec::new();
            while !raw_headers.ends_with(b"\r\n\r\n") {
                let n = input.read_until(b'\n', &mut raw_headers)?;
                ensure!(
                    n > 0 && raw_headers.len() <= 65536,
                    "Incomplete or oversized HTTP headers"
                );
            }
            let mut parsed_headers = [httparse::EMPTY_HEADER; 128];
            let mut reply = httparse::Response::new(&mut parsed_headers);
            ensure!(
                reply.parse(&raw_headers)?.is_complete(),
                "Malformed HTTP response"
            );
            let code = reply.code.unwrap_or(0);
            let hdr = |name: &str| {
                reply
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case(name))
                    .and_then(|h| std::str::from_utf8(h.value).ok())
                    .map(str::trim)
            };
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                let loc = hdr("location").context("Redirect missing Location")?;
                current = check_same_host_redirect(&current, loc)?;
                if matches!(code, 301..=303) {
                    method = "GET";
                    payload = None;
                }
                continue;
            }
            if !(200..300).contains(&code) {
                return Err(HttpError {
                    code,
                    url: current.to_string(),
                }
                .into());
            }

            let read_cap = if prefix { limit } else { limit + 1 } as u64;
            let mut out = Vec::new();
            let chunked = hdr("transfer-encoding")
                .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
            if chunked {
                let mut dec = chunked_transfer::Decoder::new(input).take(read_cap);
                if prefix {
                    let _ = dec.read_to_end(&mut out);
                } else {
                    dec.read_to_end(&mut out)?;
                }
            } else if let Some(cl) = hdr("content-length").and_then(|s| s.parse::<usize>().ok()) {
                if !prefix && cl > limit {
                    bail!("Provider response too large");
                }
                let to_read = if prefix { cl.min(limit) } else { cl };
                let mut taker = input.take(to_read as u64);
                taker.read_to_end(&mut out)?;
            } else {
                let mut taker = input.take(read_cap);
                if prefix {
                    let _ = taker.read_to_end(&mut out);
                } else {
                    taker.read_to_end(&mut out)?;
                }
            }
            if !prefix && out.len() > limit {
                bail!("Provider response too large");
            }
            if hdr("content-encoding").is_some_and(|v| v.eq_ignore_ascii_case("gzip")) {
                let mut decoded = Vec::new();
                GzDecoder::new(out.as_slice())
                    .take(read_cap)
                    .read_to_end(&mut decoded)?;
                if !prefix && decoded.len() > limit {
                    bail!("Provider response too large");
                }
                return Ok(decoded);
            }
            return Ok(out);
        }
        bail!("Too many redirects")
    }
}

impl Http for RealHttp {
    fn read(&self, url: &str, opts: &RequestOpts<'_>) -> Result<Vec<u8>> {
        let full = build_url(url, &opts.query)?;
        let body_bytes = opts.body.as_ref().map(serde_json::to_vec).transpose()?;
        let limit = opts.limit.unwrap_or(DEFAULT_LIMIT);
        for attempt in 0..2 {
            match self.single_request(
                &full,
                body_bytes.as_deref(),
                &opts.headers,
                limit,
                opts.prefix,
            ) {
                Ok(data) => return Ok(data),
                Err(err) => {
                    if err.downcast_ref::<HttpError>().is_some()
                        || attempt > 0
                        || body_bytes.is_some()
                        || err.to_string().contains("Redirect outside")
                        || err.to_string().contains("HTTPS required")
                        || err.to_string().contains("too large")
                    {
                        return Err(err);
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        unreachable!()
    }
}

pub fn get_json(http: &dyn Http, url: &str, opts: &RequestOpts<'_>) -> Result<V> {
    let bytes = http.read(url, opts)?;
    serde_json::from_slice(&bytes).context("Invalid JSON from provider")
}

pub fn get_csv_rows(
    http: &dyn Http,
    url: &str,
    opts: &RequestOpts<'_>,
    delimiter: u8,
) -> Result<Vec<BTreeMap<String, String>>> {
    let bytes = http.read(url, opts)?;
    let text = String::from_utf8(bytes).context("Invalid UTF-8 CSV")?;
    let clean = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .from_reader(clean.as_bytes());
    let headers: Vec<String> = rdr.headers()?.iter().map(|s| s.to_owned()).collect();
    let mut out = Vec::new();
    for rec in rdr.records() {
        let Ok(rec) = rec else {
            if opts.prefix {
                break;
            }
            continue;
        };
        let mut row = BTreeMap::new();
        for (i, h) in headers.iter().enumerate() {
            row.insert(h.clone(), rec.get(i).unwrap_or("").to_owned());
        }
        out.push(row);
    }
    Ok(out)
}

pub fn token(s: &str) -> Result<String> {
    let bytes = s.as_bytes();
    ensure!(
        !bytes.is_empty()
            && bytes.len() <= 91
            && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'^')
            && bytes[1..]
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || b"_.=^:-".contains(&b)),
        "Invalid symbol or identifier"
    );
    Ok(url::form_urlencoded::byte_serialize(bytes).collect())
}

pub fn bound(n: i64, maximum: i64) -> Result<usize> {
    ensure!(n >= 1 && n <= maximum, "Expected 1 to {maximum}");
    Ok(n as usize)
}

pub fn number_val(v: &V) -> Result<f64> {
    match v {
        V::Number(n) => {
            let f = n.as_f64().context("Missing or nonfinite value")?;
            ensure!(f.is_finite(), "Missing or nonfinite value");
            Ok(f)
        }
        V::String(s) => number_str(s),
        _ => bail!("Missing or nonfinite value"),
    }
}

pub fn number_str(s: &str) -> Result<f64> {
    let f: f64 = s
        .trim()
        .replace(',', "")
        .parse()
        .map_err(|_| anyhow!("Missing or nonfinite value"))?;
    ensure!(f.is_finite(), "Missing or nonfinite value");
    Ok(f)
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub fn stamp(seconds: f64) -> Result<String> {
    ensure!(seconds.is_finite(), "Invalid timestamp");
    let secs = seconds.trunc() as i64;
    let dt = DateTime::<Utc>::from_timestamp(secs, 0).context("Invalid timestamp")?;
    Ok(dt.to_rfc3339_opts(SecondsFormat::Secs, false))
}

pub fn today() -> NaiveDate {
    Utc::now().date_naive()
}

pub fn business_days(count: usize) -> Vec<NaiveDate> {
    let day = today();
    let mut out = Vec::new();
    for i in 0..(count + 4) as i64 {
        let d = day - ChronoDuration::days(i);
        if d.weekday().number_from_monday() <= 5 {
            out.push(d);
        }
    }
    out
}

pub fn format_sig6(v: f64) -> String {
    if v == 0.0 {
        return "0".to_owned();
    }
    let abs = v.abs();
    if !(1e-4..1e6).contains(&abs) {
        let s = format!("{v:.5e}");
        let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let mant = mant.trim_end_matches('0').trim_end_matches('.');
        let exp_num: i32 = exp.parse().unwrap_or(0);
        format!("{mant}e{exp_num:+03}")
    } else {
        let digits = abs.log10().floor() as i32;
        let dec = (5 - digits).max(0) as usize;
        let s = format!("{v:.dec$}");
        let trimmed = if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.')
        } else {
            &s
        };
        add_commas(trimmed)
    }
}

fn add_commas(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut grouped = String::new();
    for (idx, ch) in int_part.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let int_grouped: String = grouped.chars().rev().collect();
    match frac_part {
        Some(f) => format!("{sign}{int_grouped}.{f}"),
        None => format!("{sign}{int_grouped}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn card(
    key: &str,
    title: &str,
    source: &str,
    value: f64,
    unit: &str,
    as_of: Option<&str>,
    ttl: i64,
    history: Option<&BTreeMap<String, f64>>,
) -> Result<V> {
    ensure!(value.is_finite(), "Missing or nonfinite value");
    let when = match as_of {
        Some(s) => s.to_owned(),
        None => now_iso(),
    };
    let day_str = when.get(..10).unwrap_or(&when);
    let day = NaiveDate::parse_from_str(day_str, "%Y-%m-%d").context("Invalid observation date")?;
    let stale = (today() - day).num_days() > ttl;
    let suffix = if as_of.is_some() { "" } else { " (retrieved)" };
    let mut obj = Map::new();
    obj.insert("id".into(), json!(key));
    obj.insert("source".into(), json!(source));
    obj.insert("title".into(), json!(title));
    obj.insert("latest".into(), json!(value));
    obj.insert("unit".into(), json!(unit));
    obj.insert("as_of".into(), json!(when));
    obj.insert("stale".into(), json!(stale));
    obj.insert(
        "date_kind".into(),
        json!(if as_of.is_some() {
            "observed"
        } else {
            "retrieved"
        }),
    );
    obj.insert(
        "summary_line".into(),
        json!(format!(
            "{title} · {} {unit} · {source} · {when}{suffix}",
            format_sig6(value)
        )),
    );
    if let Some(hist) = history {
        for days in [7_i64, 30_i64] {
            let cutoff = (day - ChronoDuration::days(days))
                .format("%Y-%m-%d")
                .to_string();
            if let Some((base_date, &base_val)) = hist
                .iter()
                .filter(|(d, _)| d.get(..10).unwrap_or(d.as_str()) <= cutoff.as_str())
                .max_by(|(a, _), (b, _)| a.cmp(b))
            {
                ensure!(base_val.is_finite(), "Missing or nonfinite value");
                obj.insert(format!("delta_{days}d"), json!(value - base_val));
                obj.insert(format!("baseline_{days}d"), json!(base_date));
            }
        }
    }
    Ok(V::Object(obj))
}

pub fn series(
    key: &str,
    title: &str,
    source: &str,
    points: &BTreeMap<String, f64>,
    unit: &str,
    ttl: i64,
) -> Result<V> {
    let (last_date, &last_val) = points
        .iter()
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .context("No observations returned")?;
    card(
        key,
        title,
        source,
        last_val,
        unit,
        Some(last_date),
        ttl,
        Some(points),
    )
}

pub fn median(mut values: Vec<f64>) -> Result<f64> {
    ensure!(!values.is_empty(), "No observations returned");
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    Ok(if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    })
}

pub type OrderedEntries = Vec<(String, String)>;
pub type Groups = Vec<(String, OrderedEntries)>;

pub fn parse_groups(json_str: &str) -> Result<Groups> {
    struct EntryMap;
    impl<'de> serde::de::DeserializeSeed<'de> for EntryMap {
        type Value = OrderedEntries;
        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> std::result::Result<Self::Value, D::Error> {
            struct Vis;
            impl<'de> serde::de::Visitor<'de> for Vis {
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
            deserializer.deserialize_map(Vis)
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

    let mut de = serde_json::Deserializer::from_str(json_str);
    Ok(serde::Deserializer::deserialize_map(&mut de, GroupMap)?)
}

pub fn all_providers() -> OrderedEntries {
    parse_groups(CATALOGUE)
        .expect("embedded providers.json")
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect()
}

pub fn enabled(folder: &Path) -> Result<BTreeSet<String>> {
    let known: BTreeSet<String> = all_providers().into_iter().map(|(id, _)| id).collect();
    let path = folder.join("providers.json");
    if !path.try_exists()? {
        return Ok(known);
    }
    let raw = std::fs::read(&path)?;
    let parsed: V = serde_json::from_slice(&raw)
        .map_err(|_| anyhow!("Invalid provider settings. Check your dashboard."))?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| anyhow!("Invalid provider settings. Check your dashboard."))?;
    let mut out = BTreeSet::new();
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| anyhow!("Invalid provider settings. Check your dashboard."))?;
        ensure!(
            known.contains(s),
            "Invalid provider settings. Check your dashboard."
        );
        out.insert(s.to_owned());
    }
    Ok(out)
}

// Parameter extraction helpers for actions
#[derive(Clone, Copy)]
pub struct ParamSpec {
    pub name: &'static str,
    pub required: bool,
    pub is_list: bool,
}

pub const fn req(name: &'static str) -> ParamSpec {
    ParamSpec {
        name,
        required: true,
        is_list: false,
    }
}

pub const fn opt(name: &'static str) -> ParamSpec {
    ParamSpec {
        name,
        required: false,
        is_list: false,
    }
}

pub const fn opt_list(name: &'static str) -> ParamSpec {
    ParamSpec {
        name,
        required: false,
        is_list: true,
    }
}

pub type ActionFn = fn(&dyn Http, &Map<String, V>) -> Result<V>;

pub struct ActionDef {
    pub full_name: &'static str,
    pub signature: &'static str,
    pub params: &'static [ParamSpec],
    pub handler: ActionFn,
}

pub fn validate_params(def: &ActionDef, params: &Map<String, V>) -> Result<()> {
    for p in def.params {
        if p.required && !params.contains_key(p.name) {
            bail!("Missing required parameter: {}", p.name);
        }
    }
    for (k, v) in params {
        let Some(spec) = def.params.iter().find(|p| p.name == k) else {
            bail!("Unknown parameter: {k}");
        };
        if let Some(s) = v.as_str() {
            ensure!(s.len() <= 512, "Parameter too long");
        }
        if spec.is_list {
            let arr = v
                .as_array()
                .ok_or_else(|| anyhow!("Expected a list of identifiers"))?;
            ensure!(
                arr.len() <= 20
                    && arr
                        .iter()
                        .all(|x| x.as_str().is_some_and(|s| s.len() <= 80)),
                "Use a list of up to 20 identifiers"
            );
        } else if v.is_object() || v.is_array() {
            let arr = v
                .as_array()
                .ok_or_else(|| anyhow!("Use a list of up to 20 identifiers"))?;
            ensure!(
                arr.len() <= 20
                    && arr
                        .iter()
                        .all(|x| x.as_str().is_some_and(|s| s.len() <= 80)),
                "Use a list of up to 20 identifiers"
            );
        }
    }
    Ok(())
}

pub fn arg_str<'a>(p: &'a Map<String, V>, key: &str, default: &'a str) -> Result<&'a str> {
    match p.get(key) {
        None | Some(V::Null) => Ok(default),
        Some(V::String(s)) => Ok(s.as_str()),
        _ => bail!("Expected string for {key}"),
    }
}

pub fn arg_opt_str<'a>(p: &'a Map<String, V>, key: &str) -> Result<Option<&'a str>> {
    match p.get(key) {
        None | Some(V::Null) => Ok(None),
        Some(V::String(s)) => Ok(Some(s.as_str())),
        _ => bail!("Expected string for {key}"),
    }
}

pub fn arg_req_str<'a>(p: &'a Map<String, V>, key: &str) -> Result<&'a str> {
    p.get(key)
        .and_then(V::as_str)
        .ok_or_else(|| anyhow!("Missing required string parameter {key}"))
}

pub fn arg_i64(p: &Map<String, V>, key: &str, default: i64) -> Result<i64> {
    match p.get(key) {
        None | Some(V::Null) => Ok(default),
        Some(V::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(|| anyhow!("Expected integer for {key}")),
        Some(V::String(s)) => s
            .parse::<i64>()
            .map_err(|_| anyhow!("Expected integer for {key}")),
        _ => bail!("Expected integer for {key}"),
    }
}

pub fn arg_bool(p: &Map<String, V>, key: &str, default: bool) -> Result<bool> {
    match p.get(key) {
        None | Some(V::Null) => Ok(default),
        Some(V::Bool(b)) => Ok(*b),
        _ => bail!("Expected boolean for {key}"),
    }
}

pub fn arg_list(p: &Map<String, V>, key: &str, default: &[&str]) -> Result<Vec<String>> {
    match p.get(key) {
        None | Some(V::Null) => Ok(default.iter().map(|s| (*s).to_owned()).collect()),
        Some(V::Array(arr)) => arr
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| anyhow!("Expected list of strings for {key}"))
            })
            .collect(),
        _ => bail!("Expected a list of identifiers"),
    }
}
