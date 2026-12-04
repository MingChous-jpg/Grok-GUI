use std::{fs, path::PathBuf};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    config::AppConfig,
    provider_billing::{AccountAccess, Snapshot},
    usage::Rates,
};

pub const CLI: &str = "cli";
const KEY_ENV: &str = "GROK_GUI_PROVIDER_KEY";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    #[default]
    Chat,
    Responses,
    Messages,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "OpenAI Chat Completions",
            Self::Responses => "OpenAI Responses",
            Self::Messages => "Anthropic Messages",
        }
    }

    fn config_value(self) -> &'static str {
        match self {
            Self::Chat => "chat_completions",
            Self::Responses => "responses",
            Self::Messages => "messages",
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub rates: Option<Rates>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub badge: String,
    pub base_url: String,
    pub backend: Backend,
    pub models: Vec<Model>,
    pub model: String,
    #[serde(default)]
    pub auto_models: bool,
    #[serde(default)]
    pub discovered_models: Vec<String>,
    pub balance: Option<f64>,
    pub quota: Option<f64>,
    pub calibrated_at: DateTime<Utc>,
    pub multiplier: f64,
    key: Vec<u8>,
    #[serde(default)]
    billing_token: Vec<u8>,
    #[serde(default)]
    pub(crate) billing_user: String,
    #[serde(default)]
    pub(crate) upstream: Option<Snapshot>,
}

impl Provider {
    pub fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            badge: String::new(),
            base_url: String::new(),
            backend: Backend::Chat,
            models: vec![Model::default()],
            model: String::new(),
            auto_models: false,
            discovered_models: Vec::new(),
            balance: None,
            quota: None,
            calibrated_at: Utc::now(),
            multiplier: 1.0,
            key: Vec::new(),
            billing_token: Vec::new(),
            billing_user: String::new(),
            upstream: None,
        }
    }

    pub fn initials(&self) -> String {
        let source = if self.badge.trim().is_empty() {
            &self.name
        } else {
            &self.badge
        };
        source
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_uppercase)
            .take(2)
            .collect()
    }

    pub fn key(&self) -> Result<String> {
        if self.key.is_empty() {
            return Ok(String::new());
        }
        Ok(String::from_utf8(crypt(&self.key, false)?)?)
    }

    pub fn set_key(&mut self, key: &str) -> Result<()> {
        let key = key.trim();
        if self.key().ok().as_deref() != Some(key) {
            self.key = crypt(key.as_bytes(), true)?;
            self.upstream = None;
        }
        Ok(())
    }

    pub fn has_key(&self) -> bool {
        !self.key.is_empty()
    }

    pub(crate) fn effective_multiplier(&self) -> f64 {
        self.upstream
            .as_ref()
            .and_then(|snapshot| snapshot.multiplier)
            .unwrap_or(self.multiplier)
    }

    pub(crate) fn same_billing_target(&self, other: &Self) -> bool {
        self.base_url == other.base_url
            && self.key == other.key
            && self.billing_token == other.billing_token
            && self.billing_user == other.billing_user
    }

    pub(crate) fn same_model_target(&self, other: &Self) -> bool {
        self.base_url == other.base_url && self.key == other.key && self.backend == other.backend
    }

    pub(crate) fn model_ids(&self) -> impl Iterator<Item = &str> {
        self.models.iter().map(|entry| entry.name.as_str()).chain(
            self.discovered_models.iter().filter(|name| self.auto_models
                && !self.models.iter().any(|manual| manual.name == **name)).map(String::as_str),
        )
    }

    pub(crate) fn reconcile_model(&mut self) {
        if !self.model_ids().any(|name| name == self.model) {
            let first = self.model_ids().next().unwrap_or_default().to_owned();
            self.model = first;
        }
    }

    pub(crate) fn has_billing_token(&self) -> bool {
        !self.billing_token.is_empty()
    }

    pub(crate) fn set_billing_token(&mut self, token: &str) -> Result<()> {
        if token.trim().is_empty() {
            self.billing_token.clear();
        } else {
            self.billing_token = crypt(token.trim().as_bytes(), true)?;
        }
        self.upstream = None;
        Ok(())
    }

    pub(crate) fn account_access(&self) -> Result<Option<AccountAccess>> {
        if !self.has_billing_token() {
            return Ok(None);
        }
        Ok(Some(AccountAccess {
            token: String::from_utf8(crypt(&self.billing_token, false)?)?,
            user_id: self.billing_user.clone(),
        }))
    }

    pub fn validate(&mut self) -> Result<()> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() || self.initials().is_empty() {
            bail!("请输入供应商名称或徽标字母");
        }
        if !self.has_key() {
            bail!("请输入 API Key");
        }
        if !self.multiplier.is_finite() || self.multiplier < 0.0 {
            bail!("消耗倍率必须为非负数");
        }
        let mut url = url::Url::parse(self.base_url.trim()).context("Base URL 格式无效")?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            bail!("请输入有效的 HTTP(S) Base URL");
        }
        let path = url.path().trim_end_matches('/');
        let path = ["/chat/completions", "/responses", "/messages"]
            .into_iter()
            .find_map(|suffix| path.strip_suffix(suffix))
            .unwrap_or(path)
            .to_owned();
        url.set_path(&path);
        self.base_url = url.as_str().trim_end_matches('/').to_owned();
        if self.auto_models {
            self.models.retain(|model| !model.name.trim().is_empty() || model.rates.is_some());
        } else {
            self.discovered_models.clear();
        }
        let mut names = std::collections::HashSet::new();
        for model in &mut self.models {
            model.name = model.name.trim().to_owned();
            if model.name.is_empty() || !names.insert(model.name.as_str()) {
                bail!("模型名称不能为空或重复");
            }
        }
        if self.models.is_empty() && !self.auto_models {
            bail!("至少添加一个模型");
        }
        self.reconcile_model();
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Providers {
    pub active: String,
    pub entries: Vec<Provider>,
    #[serde(default)]
    pub cli_model: Option<String>,
}

impl Default for Providers {
    fn default() -> Self {
        Self {
            active: CLI.to_owned(),
            entries: Vec::new(),
            cli_model: None,
        }
    }
}

impl Providers {
    fn path() -> Result<PathBuf> {
        Ok(AppConfig::config_dir()?.join("providers.json"))
    }

    pub fn load() -> Result<Self> {
        match fs::read(Self::path()?) {
            Ok(data) => {
                let mut store: Self = serde_json::from_slice(&data)?;
                if store.current().is_none() {
                    store.active = CLI.to_owned();
                }
                Ok(store)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let data = serde_json::to_vec_pretty(self)?;
        fs::write(&temp, data)?;
        if let Err(err) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(err.into());
        }
        Ok(())
    }

    pub fn current(&self) -> Option<&Provider> {
        self.entries
            .iter()
            .find(|provider| provider.id == self.active)
    }

    pub fn activate(&mut self, id: &str) -> bool {
        if id == CLI
            || self
                .entries
                .iter()
                .any(|entry| entry.id == id && entry.has_key() && !entry.model.is_empty())
        {
            self.active = id.to_owned();
            true
        } else {
            false
        }
    }
}

pub(crate) struct Runtime {
    home: PathBuf,
    key: String,
    pub(crate) backend: Backend,
}

impl Runtime {
    pub fn prepare(provider: &Provider) -> Result<Self> {
        let id = uuid::Uuid::parse_str(&provider.id).context("invalid provider id")?;
        let home = AppConfig::config_dir()?
            .join("provider-runtime")
            .join(id.to_string());
        fs::create_dir_all(&home)?;
        // The isolated CLI home must still see the user's managed policy layers.
        if let Some(original) = crate::config::grok_home() {
            for name in [
                "managed_config.toml",
                "requirements.toml",
                "managed-settings.json",
            ] {
                let source = original.join(name);
                let destination = home.join(name);
                match fs::copy(source, &destination) {
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if destination.exists() {
                            fs::remove_file(destination)?;
                        }
                    }
                    Err(error) => {
                        return Err(error).with_context(|| format!("无法读取 CLI 管理策略 {name}"))
                    }
                }
            }
        }
        let mut models = toml::Table::new();
        for name in provider.model_ids() {
            let mut model = toml::Table::new();
            for (name, value) in [
                ("model", name),
                ("base_url", provider.base_url.as_str()),
                ("api_backend", provider.backend.config_value()),
                ("env_key", KEY_ENV),
            ] {
                model.insert(name.to_owned(), value.into());
            }
            if let Some(reasoning) =
                crate::models_cache::Reasoning::official(name, Some(provider.backend))
            {
                model.insert(
                    "supports_reasoning_effort".into(),
                    (!reasoning.choices.is_empty()).into(),
                );
            }
            if provider.backend == Backend::Messages {
                model.insert(
                    "env_http_headers".into(),
                    toml::Value::Table(
                        [("x-api-key".into(), KEY_ENV.into())].into_iter().collect(),
                    ),
                );
                model.insert(
                    "extra_headers".into(),
                    toml::Value::Table(
                        [("anthropic-version".into(), "2023-06-01".into())]
                            .into_iter()
                            .collect(),
                    ),
                );
            }
            models.insert(name.to_owned(), toml::Value::Table(model));
        }
        let config = toml::Table::from_iter([
            ("model".into(), toml::Value::Table(models)),
            (
                "shell_environment_policy".into(),
                toml::Value::Table(
                    [("exclude".into(), toml::Value::Array(vec![KEY_ENV.into()]))]
                        .into_iter()
                        .collect(),
                ),
            ),
        ]);
        fs::write(home.join("config.toml"), toml::to_string(&config)?)?;
        Ok(Self {
            home,
            key: provider.key()?,
            backend: provider.backend,
        })
    }

    pub fn apply(&self, cmd: &mut tokio::process::Command) {
        cmd.env("GROK_HOME", &self.home)
            .env_remove("GROK_AUTH_PATH")
            .env_remove("GROK_CONFIG")
            .env_remove("GROK_CONFIG_PATH")
            .env_remove("XAI_API_KEY")
            .env_remove("GROK_API_KEY")
            .env(KEY_ENV, &self.key);
    }
}

#[cfg(windows)]
fn crypt(input: &[u8], protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI defaults to the current Windows user and owns the returned allocation.
    unsafe {
        let result = if protect {
            CryptProtectData(
                &source,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if result == 0 {
            return Err(std::io::Error::last_os_error()).context("Windows API Key 加密存储");
        }
        let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(data)
    }
}

#[cfg(not(windows))]
fn crypt(_: &[u8], _: bool) -> Result<Vec<u8>> {
    bail!("当前平台未配置系统密钥存储")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_preserves_each_model_and_rejects_unknown_ids() {
        let mut providers = Providers::default();
        let mut first = Provider::new();
        first.key = vec![1];
        first.model = "one".into();
        let mut second = Provider::new();
        second.key = vec![2];
        second.model = "two".into();
        let first_id = first.id.clone();
        let second_id = second.id.clone();
        providers.entries = vec![first, second];
        assert!(providers.activate(&first_id));
        assert_eq!(providers.current().unwrap().model, "one");
        assert!(!providers.activate("deleted"));
        assert_eq!(providers.active, first_id);
        assert!(providers.activate(&second_id));
        assert_eq!(providers.current().unwrap().model, "two");
        assert!(providers.activate(CLI));
        assert!(providers.current().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn provider_json_contains_only_protected_key() {
        let mut provider = Provider::new();
        provider.set_key("test-key-only").unwrap();
        provider.set_billing_token("test-wallet-token").unwrap();
        let json = serde_json::to_string(&provider).unwrap();
        assert!(!json.contains("test-key-only"));
        assert!(!json.contains("test-wallet-token"));
        assert_eq!(
            serde_json::from_str::<Provider>(&json).unwrap()
                .account_access().unwrap().unwrap().token,
            "test-wallet-token"
        );
        assert_eq!(
            serde_json::from_str::<Provider>(&json)
                .unwrap()
                .key()
                .unwrap(),
            "test-key-only"
        );
    }
}
