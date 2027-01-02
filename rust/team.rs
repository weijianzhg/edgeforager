//! A single profile-wide default with optional local OpenClaw role overrides.
//! The host owns routing and model lifetimes. No agent can pick a provider.
use crate::{
    analyst::{self, Analyst},
    digest, home, profile, save_json,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Chat,
    Planner,
    Research,
    Verifier,
}
use Role::*;

const ROLES: [Role; 4] = [Chat, Planner, Research, Verifier];

impl Role {
    fn key(self) -> &'static str {
        match self {
            Chat => "chat",
            Planner => "planner",
            Research => "research",
            Verifier => "verifier",
        }
    }
    pub(crate) fn model(self, p: &V) -> Result<&str> {
        let default = p["active_chat_model"]
            .as_str()
            .context("Choose a model with edgeforager setup before running research.")?;
        let value = &p["team_models"][self.key()];
        if value.is_null() {
            return Ok(default);
        }
        value.as_str().context("Invalid team model selection")
    }
}

pub(crate) fn chat(p: &V) -> Result<&str> {
    Chat.model(p)
}

fn view(p: &V, catalog: &V) -> V {
    let mut roles = json!({});
    for r in ROLES {
        roles[r.key()] = p["team_models"][r.key()].clone();
    }
    let revision = digest(json!([p["active_chat_model"], roles]).to_string());
    let models: Vec<_> = catalog
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|m| m["role"] == "chat")
        .map(|m| {
            json!({
                "id":m["id"], "name":m["display_name"],
                "backend":m["backend"], "installed":m["installed"]
            })
        })
        .collect();
    json!({"configured":p.is_object(),"default":p["active_chat_model"],"roles":roles,"models":models,"revision":revision})
}

pub(crate) fn settings() -> Result<V> {
    let p = if home().join("profile.json").try_exists()? {
        profile()?
    } else {
        V::Null
    };
    Ok(view(&p, &analyst::models()?))
}

// Never accept arbitrary fields or a non-local provider as a role override
// from a restored profile. The operator can still select a hosted default
// explicitly through setup, using the existing region and consent checks.
pub(crate) fn validate_saved(p: &V) -> Result<()> {
    let Some(roles) = p.get("team_models") else {
        return Ok(());
    };
    let fields = roles.as_object().context("Invalid team models")?;
    ensure!(
        fields.len() == ROLES.len() && ROLES.iter().all(|r| fields.contains_key(r.key())),
        "Invalid team roles"
    );
    let models = analyst::models()?;
    for id in
        std::iter::once(&p["active_chat_model"]).chain(fields.values().filter(|v| !v.is_null()))
    {
        let spec = &models[id.as_str().context("Invalid team model")?];
        ensure!(
            spec["role"] == "chat" && spec["backend"] == "llama-server",
            "Team overrides require a local model"
        );
    }
    Ok(())
}

fn apply(p: &mut V, data: &V, catalog: &V) -> Result<()> {
    let current = view(p, catalog);
    ensure!(
        data["revision"] == current["revision"],
        "Team models changed. Reload and review your choices."
    );
    let fields = data["roles"]
        .as_object()
        .context("Choose the team models.")?;
    ensure!(
        fields.len() == ROLES.len() && ROLES.iter().all(|r| fields.contains_key(r.key())),
        "Expected a choice for each team role."
    );
    let local = |id: &str| {
        catalog[id]["role"] == "chat"
            && catalog[id]["backend"] == "llama-server"
            && catalog[id]["installed"] == true
    };
    let id = data["default"]
        .as_str()
        .context("Choose a default model.")?;
    ensure!(
        local(id) || (p["active_chat_model"] == id && fields.values().all(V::is_null)),
        "Choose an installed local default to customize the team."
    );
    for value in fields.values() {
        ensure!(
            value.is_null() || value.as_str().is_some_and(local),
            "Each role must use the default or an installed local chat model."
        );
    }
    p["active_chat_model"] = json!(id);
    if fields.values().all(V::is_null) {
        p.as_object_mut()
            .context("Invalid profile")?
            .remove("team_models");
    } else {
        p["team_models"] = data["roles"].clone();
    }
    Ok(())
}

pub(crate) fn update(data: &V) -> Result<V> {
    // Profile writers acquire preferences before mandates, in that order.
    let _prefs = crate::decisions::telegram::preferences_lock()?;
    let _lock = crate::mandates::lock()?;
    let mut p = profile()?;
    let catalog = analyst::models()?;
    apply(&mut p, data, &catalog)?;
    save_json(home().join("profile.json"), &p)?;
    Ok(view(&p, &catalog))
}

// A running watcher refreshes only the routes, never a different remote
// endpoint or cloud authorization. Pin all roles for one complete scan.
pub(crate) fn refresh(start: &V) -> Result<std::borrow::Cow<'_, V>> {
    let current = profile()?;
    if current["active_chat_model"] == start["active_chat_model"]
        && current["team_models"] == start["team_models"]
    {
        return Ok(std::borrow::Cow::Borrowed(start));
    }
    if current["active_chat_model"] != start["active_chat_model"] {
        let id = current["active_chat_model"].as_str().unwrap_or_default();
        ensure!(
            analyst::models()?[id]["backend"] == "llama-server",
            "Restart research to authorize a different provider."
        );
    }
    let mut result = start.clone();
    result["active_chat_model"] = current["active_chat_model"].clone();
    result["team_models"] = current["team_models"].clone();
    Ok(std::borrow::Cow::Owned(result))
}

// Deliberately omit any model, project or file identifiers from a route error.
#[derive(Debug)]
pub(crate) struct PrivateScanRoute;
impl PrivateScanRoute {
    pub(crate) const MESSAGE: &str =
        "Private files require current managed local models for planning, research and review";
}
impl std::fmt::Display for PrivateScanRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Self::MESSAGE)
    }
}
impl std::error::Error for PrivateScanRoute {}

// All three roles can receive the question or derived private evidence. Resolve
// them before the first turn, including optional hints. Retain exact specs,
// rather than only IDs, so later dispatch cannot reload a different endpoint.
pub(crate) struct PrivateScanRoutes([V; 3]);
impl PrivateScanRoutes {
    pub(crate) fn resolve(
        files: &crate::files::MandateFiles,
        profile: &V,
        mut resolve: impl FnMut(Role) -> Result<V>,
    ) -> Result<Self> {
        let mut checked = |role| -> Result<V> {
            let spec = resolve(role).map_err(|_| PrivateScanRoute)?;
            files
                .for_analyst(profile, &spec)
                .map_err(|_| PrivateScanRoute)?;
            ensure!(
                spec["role"] == "chat" && spec["installed"] == true,
                PrivateScanRoute
            );
            Ok(spec)
        };
        let planner = checked(Planner)?;
        let research = checked(Research)?;
        let verifier = checked(Verifier)?;
        Ok(Self([planner, research, verifier]))
    }
    fn spec(&self, role: Role) -> Result<&V> {
        Ok(&self.0[match role {
            Planner => 0,
            Research => 1,
            Verifier => 2,
            Chat => return Err(PrivateScanRoute.into()),
        }])
    }
    pub(crate) fn require_same(&self, role: Role, spec: &V) -> Result<()> {
        ensure!(self.spec(role)? == spec, PrivateScanRoute);
        Ok(())
    }
}

fn require_current_private_routes(p: &V) -> Result<()> {
    let current = profile().map_err(|_| PrivateScanRoute)?;
    ensure!(
        current["active_chat_model"] == p["active_chat_model"]
            && current["team_models"] == p["team_models"],
        PrivateScanRoute
    );
    Ok(())
}

// Only one managed model per worker. Roles using the same model share a
// warm server, never a sandbox or a conversation. Drop before switching.
pub(crate) enum Session<'a> {
    Fixed(&'a Analyst),
    Routed {
        profile: &'a V,
        region: Option<&'a str>,
        slot: &'a mut Option<Analyst>,
    },
}
impl Session<'_> {
    pub(crate) fn preflight_private_scan(
        &self,
        profile: &V,
        files: &crate::files::MandateFiles,
    ) -> Result<PrivateScanRoutes> {
        files.require_current().map_err(|_| PrivateScanRoute)?;
        match self {
            Self::Fixed(model) => {
                PrivateScanRoutes::resolve(files, profile, |_| Ok(model.spec().clone()))
            }
            Self::Routed {
                profile: p,
                region,
                slot,
            } => {
                require_current_private_routes(p)?;
                let routes = PrivateScanRoutes::resolve(files, profile, |role| {
                    analyst::selected_model(role.model(p)?, *region)
                })?;
                if let Some(warm) = slot.as_ref() {
                    for role in [Planner, Research, Verifier] {
                        if routes.spec(role)?["id"] == warm.model_id() {
                            routes.require_same(role, warm.spec())?;
                        }
                    }
                }
                Ok(routes)
            }
        }
    }

    pub(crate) fn scan_analyst(
        &mut self,
        role: Role,
        routes: Option<&PrivateScanRoutes>,
        profile: &V,
        files: Option<&crate::files::MandateFiles>,
    ) -> Result<&Analyst> {
        let (routes, files) = match (routes, files) {
            (None, None) => return self.analyst(role),
            (Some(routes), Some(files)) => (routes, files),
            _ => return Err(PrivateScanRoute.into()),
        };
        files.require_current().map_err(|_| PrivateScanRoute)?;
        let spec = routes.spec(role)?;
        files
            .for_analyst(profile, spec)
            .map_err(|_| PrivateScanRoute)?;
        let model = match self {
            Self::Fixed(model) => *model,
            Self::Routed {
                profile: p,
                region,
                slot,
            } => {
                require_current_private_routes(p)?;
                let id = role.model(p).map_err(|_| PrivateScanRoute)?;
                let current = analyst::selected_model(id, *region).map_err(|_| PrivateScanRoute)?;
                routes.require_same(role, &current)?;
                if let Some(warm) = slot.as_ref().filter(|a| a.model_id() == id) {
                    routes.require_same(role, warm.spec())?;
                } else {
                    slot.take();
                    **slot = Some(Analyst::from_private_spec(spec.clone())?);
                }
                // Startup can take time. A changed route must not receive a
                // turn just because it was valid when the process started.
                require_current_private_routes(p)?;
                let current = analyst::selected_model(id, *region).map_err(|_| PrivateScanRoute)?;
                routes.require_same(role, &current)?;
                slot.as_ref().context("Model unavailable")?
            }
        };
        files.require_current().map_err(|_| PrivateScanRoute)?;
        routes.require_same(role, model.spec())?;
        files
            .for_analyst(profile, model.spec())
            .map_err(|_| PrivateScanRoute)?;
        Ok(model)
    }

    pub(crate) fn analyst(&mut self, role: Role) -> Result<&Analyst> {
        let (profile, region, slot) = match self {
            Self::Fixed(model) => return Ok(model),
            Self::Routed {
                profile,
                region,
                slot,
            } => (*profile, *region, &mut **slot),
        };
        let id = role.model(profile)?;
        if slot.as_ref().is_none_or(|a| a.model_id() != id) {
            slot.take();
            *slot = Some(Analyst::new(id, region)?);
        }
        slot.as_ref().context("Model unavailable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_choices_pin_only_explicit_overrides_and_hide_private_fields() -> Result<()> {
        let models = json!({
          "tiny":{"id":"tiny","role":"chat","backend":"llama-server","installed":true,"resolved_path":"private"},
          "large":{"id":"large","role":"chat","backend":"llama-server","installed":true},
          "cloud":{"id":"cloud","role":"chat","backend":"bedrock","installed":true},
          "missing":{"id":"missing","role":"chat","backend":"llama-server","installed":false},
          "specialist":{"role":"decision","backend":"llama-server","installed":true}
        });
        let mut p = json!({"active_chat_model":"tiny","notifications":{"secret":"private"}});
        let mut body = view(&p, &models);
        assert!(!body.to_string().contains("private"));
        assert_eq!(body["models"].as_array().unwrap().len(), 4);
        for value in ["cloud", "missing", "unknown", "specialist"] {
            body["roles"]["chat"] = json!(value);
            assert!(apply(&mut p, &body, &models).is_err());
        }
        body["roles"]["chat"] = json!("large");
        body["roles"]["planner"] = json!("large");
        apply(&mut p, &body, &models)?;
        assert_eq!(chat(&p)?, "large");
        assert_eq!(Planner.model(&p)?, "large");
        assert_eq!(Research.model(&p)?, "tiny");
        assert_eq!(Verifier.model(&p)?, "tiny");
        assert!(apply(&mut p, &body, &models).is_err());
        let mut next = view(&p, &models);
        next["default"] = json!("cloud");
        assert!(apply(&mut p, &next, &models).is_err());
        next["default"] = json!("large");
        apply(&mut p, &next, &models)?;
        assert_eq!(Verifier.model(&p)?, "large");
        assert_eq!(p["notifications"]["secret"], "private");
        Ok(())
    }
}
