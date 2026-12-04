//! Read `~/.grok/models_cache.json` — same source as the official CLI catalog.
//! Used for context_window, reasoning efforts, and model labels.

use crate::config::grok_home;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    /// Context window tokens from CLI catalog (`info.context_window`).
    pub context_window: Option<u64>,
    pub supports_reasoning_effort: bool,
    pub reasoning_efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub auto_compact_threshold_percent: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelsCache {
    pub models: HashMap<String, ModelInfo>,
    pub default_model_id: Option<String>,
    pub origin: Option<String>,
    pub fetched_at: Option<String>,
    pub path: Option<PathBuf>,
}

// The disk catalog expires. A catalog sent by the agent stays until the provider changes.
static CACHE: Mutex<Option<(Option<Instant>, ModelsCache)>> = Mutex::new(None);
const TTL: Duration = Duration::from_secs(30);

fn cache_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(h) = grok_home() {
        out.push(h.join("models_cache.json"));
    }
    if let Ok(h) = std::env::var("GROK_HOME") {
        let p = PathBuf::from(h).join("models_cache.json");
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Load (or return cached) models catalog from disk.
pub fn load_models_cache() -> ModelsCache {
    if let Ok(guard) = CACHE.lock() {
        if let Some((at, ref c)) = *guard {
            if at.is_none_or(|at| at.elapsed() < TTL) {
                return c.clone();
            }
        }
    }

    let mut best = ModelsCache::default();
    for path in cache_paths() {
        if let Some(c) = parse_models_cache_file(&path) {
            best = c;
            break;
        }
    }

    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Some(Instant::now()), best.clone()));
    }
    best
}

/// Drop the current provider's catalog.
pub fn invalidate_models_cache() {
    if let Ok(mut guard) = CACHE.lock() {
        *guard = None;
    }
}

/// Merge a live ACP catalog (`_x.ai/models/update` / session/new models) into the
/// in-memory cache so context windows and effort lists stay fresh during a session.
pub fn merge_live_catalog(
    entries: &[crate::acp::ModelCatalogEntry],
    current_model_id: Option<&str>,
) {
    if entries.is_empty() {
        return;
    }
    let mut cache = load_models_cache();
    for e in entries {
        let info = ModelInfo {
            id: e.id.clone(),
            name: e.name.clone(),
            context_window: e
                .context_window
                .or_else(|| cache.models.get(&e.id).and_then(|m| m.context_window)),
            supports_reasoning_effort: e.supports_reasoning_effort
                || cache
                    .models
                    .get(&e.id)
                    .map(|m| m.supports_reasoning_effort)
                    .unwrap_or(false),
            reasoning_efforts: if e.reasoning_efforts.is_empty() {
                cache
                    .models
                    .get(&e.id)
                    .map(|m| m.reasoning_efforts.clone())
                    .unwrap_or_default()
            } else {
                e.reasoning_efforts.clone()
            },
            default_effort: e.default_effort.clone().or_else(|| {
                cache
                    .models
                    .get(&e.id)
                    .and_then(|m| m.default_effort.clone())
            }),
            auto_compact_threshold_percent: cache
                .models
                .get(&e.id)
                .and_then(|m| m.auto_compact_threshold_percent),
        };
        cache.models.insert(e.id.clone(), info);
    }
    if let Some(id) = current_model_id {
        if !id.is_empty() {
            cache.default_model_id = Some(id.to_string());
        }
    }
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((None, cache));
    }
}

fn parse_models_cache_file(path: &PathBuf) -> Option<ModelsCache> {
    let raw = std::fs::read_to_string(path).ok()?;
    parse_models_cache_json(&raw, Some(path.clone()))
}

pub fn parse_models_cache_json(raw: &str, path: Option<PathBuf>) -> Option<ModelsCache> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let models_obj = v.get("models")?.as_object()?;
    let mut models = HashMap::new();
    let mut first_id = None;

    for (id, body) in models_obj {
        if id.trim().is_empty() {
            continue;
        }
        let info = body.get("info").unwrap_or(body);
        let hidden = info
            .get("hidden")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if hidden {
            continue;
        }
        let name = info
            .get("name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        let context_window = info
            .get("context_window")
            .or_else(|| info.get("contextWindow"))
            .and_then(|x| {
                x.as_u64()
                    .or_else(|| x.as_f64().map(|f| f as u64))
                    .or_else(|| x.as_i64().map(|i| i.max(0) as u64))
            });
        let supports_reasoning_effort = info
            .get("supports_reasoning_effort")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        let mut reasoning_efforts = Vec::new();
        let mut default_effort = None;
        if let Some(arr) = info.get("reasoning_efforts").and_then(|a| a.as_array()) {
            for e in arr {
                let eid = e
                    .get("id")
                    .or_else(|| e.get("value"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if eid.is_empty() {
                    continue;
                }
                if e.get("default").and_then(|x| x.as_bool()).unwrap_or(false) {
                    default_effort = Some(eid.clone());
                }
                reasoning_efforts.push(eid);
            }
        }
        if default_effort.is_none() {
            if let Some(re) = info.get("reasoning_effort").and_then(|x| x.as_str()) {
                default_effort = Some(re.to_string());
            }
        }
        let auto_compact_threshold_percent = info
            .get("auto_compact_threshold_percent")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32);

        if first_id.is_none() {
            first_id = Some(id.clone());
        }
        models.insert(
            id.clone(),
            ModelInfo {
                id: id.clone(),
                name,
                context_window,
                supports_reasoning_effort,
                reasoning_efforts,
                default_effort,
                auto_compact_threshold_percent,
            },
        );
    }

    if models.is_empty() {
        return None;
    }

    let default_model_id = models
        .keys()
        .find(|k| k.as_str() == "grok-4.5")
        .cloned()
        .or(first_id);

    Some(ModelsCache {
        models,
        default_model_id,
        origin: v
            .get("origin")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        fetched_at: v
            .get("fetched_at")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        path,
    })
}

/// Context window for a model id from CLI cache. `None` if unknown.
pub fn context_window_for(model_id: &str) -> Option<u64> {
    let cache = load_models_cache();
    let id = model_id.trim();
    if id.is_empty() {
        return cache
            .default_model_id
            .as_ref()
            .and_then(|d| cache.models.get(d))
            .and_then(|m| m.context_window);
    }
    cache
        .models
        .get(id)
        .or_else(|| {
            // case-insensitive match
            cache
                .models
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(id))
                .map(|(_, v)| v)
        })
        .and_then(|m| m.context_window)
}

/// List model ids from cache (for picker); falls back to empty.
pub fn catalog_model_ids() -> Vec<String> {
    let cache = load_models_cache();
    let mut ids: Vec<String> = cache.models.keys().cloned().collect();
    ids.sort();
    ids
}

#[derive(Default)]
pub(crate) struct Reasoning {
    pub choices: Vec<String>,
    pub default: Option<String>,
    pub multi_agent: bool,
}

impl Reasoning {
    pub fn official(model: &str, backend: Option<crate::providers::Backend>) -> Option<Self> {
        let model = model.trim().rsplit('/').next()?.to_ascii_lowercase();
        let model = model.strip_suffix("-latest").unwrap_or(&model);
        let (choices, default, multi_agent): (&[&str], _, _) = match model {
            "grok-4.7" | "grok-4.7-fast" | "grok-4.6" => {
                (&["low", "medium", "high", "xhigh"], Some("high"), false)
            }
            "grok-4.5" => (&["low", "medium", "high"], Some("high"), false),
            // Grok 4.3 also accepts `none` via HTTP. Grok CLI 1.0.100 omits it
            // from the request, so only expose the levels the CLI can apply.
            "grok-4.3" => (&["low", "medium"], Some("low"), false),
            "grok-4.20-multi-agent" | "grok-4.20-multi-agent-0309" => {
                if backend.is_none_or(|backend| backend == crate::providers::Backend::Responses) {
                    // Low/medium both select 4 agents; high/xhigh both select 16.
                    (&["low", "high"], None, true)
                } else {
                    (&[], None, true)
                }
            }
            "grok-4.20"
            | "grok-4.20-0309"
            | "grok-4.20-reasoning"
            | "grok-4.20-non-reasoning"
            | "grok-4.20-0309-reasoning"
            | "grok-4.20-0309-non-reasoning" => (&[], None, false),
            _ => return None,
        };
        Some(Self {
            choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
            default: default.map(str::to_owned),
            multi_agent,
        })
    }

    pub fn for_model(model: &str, backend: Option<crate::providers::Backend>) -> Self {
        if let Some(official) = Self::official(model, backend) {
            return official;
        }
        let model = model.trim();
        if model.is_empty() {
            return Self::default();
        }
        let cache = load_models_cache();
        let Some(info) = cache.models.get(model) else {
            return Self::default();
        };
        let choices = info
            .reasoning_efforts
            .iter()
            .filter(|effort| !matches!(effort.as_str(), "auto" | "none"))
            .cloned()
            .collect();
        Self {
            choices,
            default: info.default_effort.clone(),
            multi_agent: false,
        }
    }

    pub fn selected<'a>(&self, config: &'a crate::config::AppConfig) -> Option<&'a str> {
        let value = config.model_efforts.get(config.model.trim())?;
        self.choices.contains(value).then_some(value.as_str())
    }

    pub fn effective<'a>(&'a self, config: &'a crate::config::AppConfig) -> Option<&'a str> {
        self.selected(config).or_else(|| {
            self.default
                .as_ref()
                .filter(|value| self.choices.contains(value))
                .map(String::as_str)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_context_window() {
        let raw = r#"{
          "models": {
            "grok-4.5": {
              "info": {
                "id": "grok-4.5",
                "name": "Grok 4.5",
                "context_window": 500000,
                "hidden": false,
                "supports_reasoning_effort": true,
                "reasoning_efforts": [
                  { "id": "high", "default": true },
                  { "id": "medium" },
                  { "id": "low" }
                ]
              }
            }
          }
        }"#;
        let c = parse_models_cache_json(raw, None).expect("parse");
        assert_eq!(
            c.models.get("grok-4.5").and_then(|m| m.context_window),
            Some(500_000)
        );
    }

    #[test]
    fn official_reasoning_levels_follow_model_capabilities() {
        assert_eq!(
            Reasoning::official("grok-4.7", None).unwrap().choices,
            ["low", "medium", "high", "xhigh"]
        );
        assert_eq!(
            Reasoning::official("grok-4.5", None).unwrap().choices,
            ["low", "medium", "high"]
        );
        let grok_43 = Reasoning::official("grok-4.3", None).unwrap();
        assert_eq!(grok_43.choices, ["low", "medium"]);
        assert_eq!(grok_43.default.as_deref(), Some("low"));
        assert!(Reasoning::official("grok-4.20", None)
            .unwrap()
            .choices
            .is_empty());

        use crate::providers::Backend;
        let model = "grok-4.20-multi-agent";
        assert!(Reasoning::for_model(model, Some(Backend::Responses)).multi_agent);
        assert!(Reasoning::for_model(model, Some(Backend::Chat))
            .choices
            .is_empty());
    }

    #[test]
    fn stored_effort_applies_only_to_its_model_and_valid_levels() {
        use crate::config::AppConfig;
        let mut config = AppConfig {
            model: "grok-4.6".into(),
            model_efforts: [
                ("grok-4.6".into(), "xhigh".into()),
                ("grok-4.3".into(), "high".into()),
            ]
            .into_iter()
            .collect(),
            ..AppConfig::default()
        };
        assert_eq!(
            Reasoning::for_model(&config.model, None).effective(&config),
            Some("xhigh")
        );
        config.model = "grok-4.3".into();
        assert_eq!(
            Reasoning::for_model(&config.model, None).effective(&config),
            Some("low")
        );
        config.model = "grok-4.5".into();
        assert_eq!(
            Reasoning::for_model(&config.model, None).effective(&config),
            Some("high")
        );
    }
}
