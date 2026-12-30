//! Embedded market dashboard. The default replay does not need a profile,
//! writable directory, JavaScript runtime on the host, or external network.
use anyhow::Result;
use tiny_http::{Header, Method, Response, Server};

#[derive(clap::Args)]
pub struct Options {
    /// Local HTTP port. Use 0 to pick a free port
    #[arg(long, default_value_t = 18896)]
    port: u16,
}

pub fn page(with_watch: bool) -> String {
    let html = include_str!("demo/index.html");
    if with_watch {
        html.replace("data-mode=\"offline\"", "data-mode=\"watch\"")
    } else {
        html.to_owned()
    }
}

pub(crate) fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/market.css" => ("text/css", include_bytes!("demo/market.css")),
        "/market.js" => ("text/javascript", include_bytes!("demo/market.js")),
        "/Inter.woff2" => ("font/woff2", include_bytes!("web/Inter.woff2")),
        "/Mono.woff2" => ("font/woff2", include_bytes!("web/Mono.woff2")),
        "/favicon.svg" => ("image/svg+xml", include_bytes!("../src/assets/favicon.svg")),
        "/mo.png" => ("image/png", include_bytes!("../src/assets/mo.png")),
        _ => return None,
    })
}

impl Options {
    pub fn run(self) -> Result<()> {
        let port = self.port;
        let server = Server::http(("127.0.0.1", port)).map_err(|e| {
            anyhow::anyhow!("Cannot start demo on port {port}. Try edgeforager demo --port 0. {e}")
        })?;
        let host = server.server_addr().to_string();
        #[cfg(analyst_host)]
        let with_watch = std::env::var_os("HOME").is_some()
            && (crate::home().join("mandates.json").is_file()
                || crate::home().join("collection.json").is_file());
        #[cfg(not(analyst_host))]
        let with_watch = false;
        let page = page(with_watch);
        let connect = if with_watch { "'self'" } else { "'none'" };
        println!("Simulated prices and recorded AI explanations. The demo never starts a scanner.");
        println!("Open http://{host}/ for EdgeForager market insights. Press Ctrl+C to stop.");
        let policy = format!(
            "default-src 'none'; connect-src {connect}; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        for request in server.incoming_requests() {
            let local = request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Host") && h.value.as_str() == host);
            #[cfg(analyst_host)]
            let snapshot;
            let (status, mime, bytes): (_, _, &[u8]) = if !local {
                (403, "text/plain", b"Local requests only")
            } else if !matches!(request.method(), Method::Get | Method::Head) {
                (405, "text/plain", b"Read only")
            } else if request.url() == "/" {
                (200, "text/html; charset=utf-8", page.as_bytes())
            } else if with_watch
                && matches!(
                    request.url(),
                    "/market-available" | "/edgeforager/insights.local.json"
                )
            {
                #[cfg(analyst_host)]
                {
                    snapshot = crate::market_insights::response(
                        None,
                        request.url() == "/market-available",
                    );
                    match &snapshot {
                        Ok(bytes) => (200, "application/json", bytes.as_slice()),
                        Err(_) => (503, "text/plain", b"Snapshot unavailable".as_slice()),
                    }
                }
                #[cfg(not(analyst_host))]
                unreachable!()
            } else if let Some((mime, data)) = asset(request.url()) {
                (200, mime, data)
            } else {
                (404, "text/plain", b"Not found")
            };
            let mut response = Response::new(status.into(), vec![], bytes, Some(bytes.len()), None);
            for (name, value) in [
                ("Content-Type", mime),
                ("Cache-Control", "no-store"),
                ("Cross-Origin-Resource-Policy", "same-origin"),
                ("Referrer-Policy", "no-referrer"),
                ("X-Content-Type-Options", "nosniff"),
                ("Content-Security-Policy", policy.as_str()),
            ] {
                response.add_header(Header::from_bytes(name, value).unwrap());
            }
            let _ = request.respond(response);
        }
        Ok(())
    }
}
