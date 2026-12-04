use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io::Read, time::Duration};
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Source {
    Sub2Api,
    NewApi,
    Direct,
}

impl Source {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Sub2Api => "Sub2API",
            Self::NewApi => "New API",
            Self::Direct => "API",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum BalanceKind {
    Wallet,
    KeyQuota,
    Subscription,
    UnlimitedKey,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Balance {
    pub amount: Option<f64>,
    pub limit: Option<f64>,
    pub unit: String,
    pub kind: BalanceKind,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub source: Source,
    pub fetched_at: DateTime<Utc>,
    pub balance: Option<Balance>,
    pub multiplier: Option<f64>,
}

pub(crate) struct AccountAccess {
    pub token: String,
    pub user_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FetchError {
    Credentials,
    Unavailable,
    Unsupported,
}

pub(crate) fn fetch_models(base_url: &str, key: &str, anthropic: bool) -> Result<Vec<String>, FetchError> {
    let base = Url::parse(base_url).map_err(|_| FetchError::Unsupported)?;
    if !matches!(base.scheme(), "https" | "http") || base.host().is_none()
        || !base.username().is_empty() || base.password().is_some()
    {
        return Err(FetchError::Unsupported);
    }
    if key.is_empty() {
        return Err(FetchError::Credentials);
    }
    let path = base.path().trim_end_matches('/');
    let path = if path.ends_with("/models") {
        path.to_owned()
    } else if path.rsplit('/').next().is_some_and(is_version) {
        format!("{path}/models")
    } else {
        format!("{path}/v1/models")
    };
    let client = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).redirects(0).build();
    let mut url = endpoint(&base, &path);
    let mut ids = std::collections::BTreeSet::new();
    for _ in 0..8 {
        let mut request = client.get(url.as_str()).set("Accept", "application/json");
        request = if anthropic {
            request.set("x-api-key", key).set("anthropic-version", "2023-06-01")
        } else {
            request.set("Authorization", &format!("Bearer {key}"))
        };
        let response = match request.call() {
            Ok(response) if response.status() == 200 => response,
            Ok(_) => return Err(FetchError::Unsupported),
            Err(error) => return Err(fetch_error(error)),
        };
        let value = read_json(response)?;
        let rows = value.get("data").and_then(Value::as_array).ok_or(FetchError::Unsupported)?;
        for id in rows.iter().filter_map(|row| row.get("id")?.as_str()) {
            let id = id.trim();
            if !id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control) {
                ids.insert(id.to_owned());
            }
        }
        if !anthropic || value["has_more"].as_bool() != Some(true) {
            return if ids.is_empty() { Err(FetchError::Unsupported) } else { Ok(ids.into_iter().collect()) };
        }
        let cursor = value["last_id"].as_str().filter(|cursor| !cursor.is_empty()).ok_or(FetchError::Unsupported)?;
        url.set_query(None);
        url.query_pairs_mut().append_pair("after_id", cursor);
    }
    Err(FetchError::Unsupported)
}

pub(crate) fn fetch(
    base_url: &str,
    key: &str,
    access: Option<&AccountAccess>,
) -> Result<Snapshot, FetchError> {
    let base = Url::parse(base_url).map_err(|_| FetchError::Unsupported)?;
    if !matches!(base.scheme(), "https" | "http")
        || base.host().is_none()
        || !base.username().is_empty()
        || base.password().is_some()
    {
        return Err(FetchError::Unsupported);
    }
    if key.is_empty() {
        return Err(FetchError::Credentials);
    }

    let client = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .redirects(0)
        .build();
    if let Some(kind) = DirectApi::for_url(&base) {
        let value = get_json(&client, endpoint(&base, kind.path()), Some(key), None)?;
        let balance = kind.balance(&value).ok_or(FetchError::Unsupported)?;
        return Ok(snapshot(Source::Direct, Some(balance), None));
    }

    let path = base.path().trim_end_matches('/');
    let (root, versioned) = match path.rsplit_once('/') {
        Some((root, version)) if is_version(version) => (root.to_owned(), path.to_owned()),
        _ => (path.to_owned(), format!("{path}/v1")),
    };

    let (usage, billing) = std::thread::scope(|scope| {
        let usage_url = endpoint(&base, &format!("{versioned}/usage"));
        let usage = scope.spawn(|| get_json(&client, usage_url, Some(key), None));
        let billing_url = endpoint(&base, &format!("{versioned}/sub2api/billing"));
        let billing = get_json(&client, billing_url, Some(key), None);
        (usage.join().expect("billing request panicked"), billing)
    });
    if usage.as_ref().is_ok_and(|value| {
        matches!(
            value["mode"].as_str(),
            Some("quota_limited" | "unrestricted")
        ) && value["isValid"].as_bool() == Some(false)
    }) {
        return Err(FetchError::Credentials);
    }
    let balance = usage.as_ref().ok().and_then(sub2api_balance);
    let multiplier = billing.as_ref().ok().and_then(sub2api_multiplier);
    if balance.is_some() || multiplier.is_some() {
        return Ok(snapshot(Source::Sub2Api, balance, multiplier));
    }

    let token_url = endpoint(&base, &format!("{root}/api/usage/token/"));
    let token = match get_json(&client, token_url, Some(key), None) {
        Ok(value)
            if value.pointer("/data/object").and_then(Value::as_str) == Some("token_usage")
                && value.get("code").and_then(Value::as_bool) != Some(false)
                && value.get("success").and_then(Value::as_bool) != Some(false) =>
        {
            value
        }
        Ok(_) => return Err(preferred_error([usage.err(), billing.err()])),
        Err(err) => return Err(preferred_error([Some(err), usage.err(), billing.err()])),
    };
    let (status, logs) = std::thread::scope(|scope| {
        let status_url = endpoint(&base, &format!("{root}/api/status"));
        let status = scope.spawn(|| get_json(&client, status_url, None, None).ok());
        let log_url = endpoint(&base, &format!("{root}/api/log/token"));
        let logs = get_json(&client, log_url, Some(key), None).ok();
        (status.join().expect("billing request panicked"), logs)
    });
    let token = &token["data"];
    if token["expires_at"]
        .as_i64()
        .is_some_and(|time| time > 0 && time <= Utc::now().timestamp())
    {
        return Err(FetchError::Credentials);
    }
    let mut balance = newapi_balance(token, status.as_ref());
    if balance.kind == BalanceKind::UnlimitedKey {
        if let Some(access) = access {
            let account = get_json(
                &client,
                endpoint(&base, &format!("{root}/api/user/self")),
                Some(&access.token),
                Some(&access.user_id),
            );
            if let Ok(value) = account {
                if value.get("success").and_then(Value::as_bool) != Some(false) {
                    if let Some(quota) = value.pointer("/data/quota").and_then(number) {
                        balance = newapi_wallet(quota, status.as_ref());
                    }
                }
            }
        }
    }
    Ok(snapshot(
        Source::NewApi,
        Some(balance),
        logs.as_ref().and_then(newapi_multiplier),
    ))
}

fn preferred_error<const N: usize>(errors: [Option<FetchError>; N]) -> FetchError {
    [FetchError::Credentials, FetchError::Unavailable]
        .into_iter()
        .find(|err| errors.contains(&Some(*err)))
        .unwrap_or(FetchError::Unsupported)
}

fn endpoint(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    url
}

fn is_version(segment: &str) -> bool {
    segment.strip_prefix('v').is_some_and(|version| {
        !version.is_empty()
            && version.bytes().all(|b| b.is_ascii_alphanumeric())
            && version.as_bytes()[0].is_ascii_digit()
    })
}

fn get_json(
    client: &ureq::Agent,
    mut url: Url,
    key: Option<&str>,
    account_user: Option<&str>,
) -> Result<Value, FetchError> {
    for _ in 0..=2 {
        let mut request = client.get(url.as_str()).set("Accept", "application/json");
        if let Some(key) = key {
            request = request.set("Authorization", &format!("Bearer {key}"));
            if account_user.is_none() {
                request = request.set("x-api-key", key);
            }
        }
        if let Some(user) = account_user.filter(|user| !user.is_empty()) {
            request = request.set("New-Api-User", user);
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(error) => return Err(fetch_error(error)),
        };
        if (300..400).contains(&response.status()) {
            let next = response
                .header("Location")
                .and_then(|location| url.join(location).ok())
                .filter(|next| {
                    next.origin() == url.origin()
                        && next.username().is_empty()
                        && next.password().is_none()
                })
                .ok_or(FetchError::Unsupported)?;
            url = next;
            continue;
        }
        return read_json(response);
    }
    Err(FetchError::Unsupported)
}

fn fetch_error(error: ureq::Error) -> FetchError {
    match error {
        ureq::Error::Status(401 | 403, _) => FetchError::Credentials,
        ureq::Error::Status(408 | 429 | 500..=599, _) | ureq::Error::Transport(_) => FetchError::Unavailable,
        ureq::Error::Status(_, _) => FetchError::Unsupported,
    }
}

fn read_json(response: ureq::Response) -> Result<Value, FetchError> {
    const LIMIT: u64 = 512 * 1024;
    let mut bytes = Vec::new();
    response.into_reader().take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| FetchError::Unavailable)?;
    if bytes.len() as u64 > LIMIT {
        return Err(FetchError::Unsupported);
    }
    serde_json::from_slice(&bytes).map_err(|_| FetchError::Unsupported)
}

fn snapshot(source: Source, balance: Option<Balance>, multiplier: Option<f64>) -> Snapshot {
    Snapshot {
        source,
        fetched_at: Utc::now(),
        balance,
        multiplier,
    }
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|number: &f64| number.is_finite())
}

fn positive(value: &Value) -> Option<f64> {
    number(value).filter(|value| *value > 0.0)
}

fn multiplier(value: &Value) -> Option<f64> {
    number(value).filter(|value| *value >= 0.0)
}

fn unit(value: &Value) -> &str {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("USD")
}

fn sub2api_balance(value: &Value) -> Option<Balance> {
    let valid = value.get("isValid")?.as_bool()?;
    let kind = match value.get("mode")?.as_str()? {
        "quota_limited" => BalanceKind::KeyQuota,
        "unrestricted" if number(&value["balance"]).is_some() => BalanceKind::Wallet,
        "unrestricted" => BalanceKind::Subscription,
        _ => return None,
    };
    if !valid {
        return None;
    }
    Some(Balance {
        amount: number(&value["remaining"])
            .or_else(|| number(&value["balance"]))
            .or_else(|| number(&value["quota"]["remaining"])),
        limit: positive(&value["quota"]["limit"]),
        unit: unit(value.get("unit").unwrap_or(&value["quota"]["unit"])).to_owned(),
        kind,
    })
}

fn sub2api_multiplier(value: &Value) -> Option<f64> {
    if value["object"].as_str()? != "sub2api.key_billing"
        || value["schema_version"].as_u64()? != 1
        || value["billing_scope"].as_str()? != "token"
    {
        return None;
    }
    multiplier(&value["effective_rate_multiplier"])
}

fn newapi_unit(status: Option<&Value>) -> (f64, &'static str) {
    let Some(status) = status.and_then(|value| value.get("data")) else {
        return (1.0 / 500_000.0, "USD");
    };
    let per_unit = positive(&status["quota_per_unit"]).unwrap_or(500_000.0);
    if status["quota_display_type"]
        .as_str()
        .is_some_and(|v| v.eq_ignore_ascii_case("CNY"))
    {
        if let Some(rate) = positive(&status["usd_exchange_rate"]) {
            return (rate / per_unit, "CNY");
        }
    }
    (1.0 / per_unit, "USD")
}

fn newapi_wallet(quota: f64, status: Option<&Value>) -> Balance {
    let (factor, unit) = newapi_unit(status);
    Balance {
        amount: converted(quota, factor),
        limit: None,
        unit: unit.to_owned(),
        kind: BalanceKind::Wallet,
    }
}

fn converted(quota: f64, factor: f64) -> Option<f64> {
    let value = quota * factor;
    value.is_finite().then_some(value)
}

fn newapi_balance(token: &Value, status: Option<&Value>) -> Balance {
    let (factor, unit) = newapi_unit(status);
    let convert = |value| number(value).and_then(|n| converted(n, factor));
    if token["unlimited_quota"].as_bool() == Some(true) {
        if let Some(quota) = number(&token["user_quota"]["total_available"]) {
            return newapi_wallet(quota, status);
        }
        return Balance {
            amount: None,
            limit: None,
            unit: unit.to_owned(),
            kind: BalanceKind::UnlimitedKey,
        };
    }
    Balance {
        amount: convert(&token["total_available"]),
        limit: convert(&token["total_granted"]).filter(|n| *n > 0.0),
        unit: unit.to_owned(),
        kind: BalanceKind::KeyQuota,
    }
}

fn newapi_multiplier(value: &Value) -> Option<f64> {
    let data = &value["data"];
    let logs = data.as_array().or_else(|| data["items"].as_array())?;
    logs.iter()
        .filter(|log| log["type"].as_u64() == Some(2))
        .find_map(|log| {
            if let Some(other) = log["other"].as_str() {
                let other: Value = serde_json::from_str(other).ok()?;
                multiplier(&other["group_ratio"])
            } else {
                multiplier(&log["other"]["group_ratio"])
            }
        })
}

enum DirectApi {
    DeepSeek,
    Moonshot(bool),
    OpenRouter,
    SiliconFlow(bool),
}

impl DirectApi {
    fn for_url(base: &Url) -> Option<Self> {
        match base.host_str()? {
            "api.deepseek.com" => Some(Self::DeepSeek),
            "api.moonshot.cn" => Some(Self::Moonshot(false)),
            "api.moonshot.ai" => Some(Self::Moonshot(true)),
            "openrouter.ai" => Some(Self::OpenRouter),
            "api.siliconflow.cn" => Some(Self::SiliconFlow(false)),
            "api.siliconflow.com" => Some(Self::SiliconFlow(true)),
            _ => None,
        }
    }

    fn path(&self) -> &'static str {
        match self {
            Self::DeepSeek => "/user/balance",
            Self::Moonshot(_) => "/v1/users/me/balance",
            Self::OpenRouter => "/api/v1/credits",
            Self::SiliconFlow(_) => "/v1/user/info",
        }
    }

    fn balance(&self, value: &Value) -> Option<Balance> {
        let currency = |global| if global { "USD" } else { "CNY" };
        let (amount, unit) = match self {
            Self::DeepSeek => {
                let rows = value["balance_infos"].as_array()?;
                let row = rows
                    .iter()
                    .find(|row| row["currency"] == "CNY")
                    .or_else(|| rows.first())?;
                (number(&row["total_balance"])?, unit(&row["currency"]))
            }
            Self::Moonshot(global) => (
                number(&value["data"]["available_balance"])?,
                currency(*global),
            ),
            Self::OpenRouter => (
                number(&value["data"]["total_credits"])? - number(&value["data"]["total_usage"])?,
                "USD",
            ),
            Self::SiliconFlow(global) => {
                (number(&value["data"]["totalBalance"])?, currency(*global))
            }
        };
        amount.is_finite().then(|| Balance {
            amount: Some(amount),
            limit: None,
            unit: unit.to_owned(),
            kind: BalanceKind::Wallet,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
        thread,
    };

    fn mock(
        routes: &[(&'static str, &'static str, &'static str, &'static str)],
    ) -> (
        String,
        mpsc::Receiver<(String, String)>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let routes = routes.to_vec();
        let (tx, rx) = mpsc::channel();
        let job = thread::spawn(move || {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            let mut seen = 0;
            while seen < routes.len() && std::time::Instant::now() < until {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                // Winsock inherits the listener's nonblocking mode on accept.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap().to_owned();
                let mut headers = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    headers.push_str(&line.to_ascii_lowercase());
                }
                tx.send((path.clone(), headers)).unwrap();
                let (_, code, extra, data) = routes.iter().find(|(p, ..)| *p == path).unwrap();
                write!(stream, "HTTP/1.1 {code}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len()).unwrap();
                seen += 1;
            }
            assert_eq!(seen, routes.len());
        });
        (format!("http://{address}"), rx, job)
    }

    #[test]
    fn model_discovery_uses_versioned_endpoint_and_bearer_key() {
        let (base, headers, job) = mock(&[("/relay/v2/models", "200 OK", "", r#"{
            "data":[{"id":"grok-4.7"},{"id":"grok-4.6"},{"id":"grok-4.7"},{"id":""}]
        }"#)]);
        let models = fetch_models(&format!("{base}/relay/v2"), "fixture-key", false).unwrap();
        assert_eq!(models, ["grok-4.6", "grok-4.7"]);
        assert!(headers.recv().unwrap().1.contains("authorization: bearer fixture-key"));
        job.join().unwrap();
    }

    #[test]
    fn anthropic_model_discovery_follows_cursor_with_backend_headers() {
        let (base, headers, job) = mock(&[
            ("/v1/models", "200 OK", "", r#"{"data":[{"id":"grok-4.6"}],"has_more":true,"last_id":"page/1"}"#),
            ("/v1/models?after_id=page%2F1", "200 OK", "", r#"{"data":[{"id":"grok-4.7"}],"has_more":false}"#),
        ]);
        assert_eq!(fetch_models(&base, "fixture-key", true).unwrap(), ["grok-4.6", "grok-4.7"]);
        for (_, headers) in headers.iter().take(2) {
            assert!(headers.contains("x-api-key: fixture-key"));
            assert!(headers.contains("anthropic-version: 2023-06-01"));
        }
        job.join().unwrap();
    }

    #[test]
    fn reads_sub2api_key_quota_and_effective_rate_from_versioned_base() {
        let (base, headers, job) = mock(&[
            (
                "/relay/v2/usage",
                "200 OK",
                "",
                r#"{"mode":"quota_limited","isValid":true,"quota":{"remaining":0,"limit":50,"unit":"USD"}}"#,
            ),
            (
                "/relay/v2/sub2api/billing",
                "200 OK",
                "",
                r#"{"object":"sub2api.key_billing","schema_version":1,"billing_scope":"token","resolved_rate_multiplier":0.6,"effective_rate_multiplier":0.9}"#,
            ),
        ]);
        let info = fetch(&format!("{base}/relay/v2"), "fixture-key", None).unwrap();
        job.join().unwrap();
        assert!(info.source == Source::Sub2Api);
        assert_eq!(info.multiplier, Some(0.9));
        let balance = info.balance.unwrap();
        assert_eq!(balance.amount, Some(0.0));
        assert_eq!(balance.limit, Some(50.0));
        assert!(headers
            .try_iter()
            .all(|(_, headers)| headers.contains("authorization: bearer fixture-key")));
    }

    #[test]
    fn reads_new_api_account_wallet_and_latest_consume_group_rate() {
        let (base, headers, job) = mock(&[
            ("/relay/v1/usage", "404 Not Found", "", "{}"),
            ("/relay/v1/sub2api/billing", "404 Not Found", "", "{}"),
            (
                "/relay/api/usage/token/",
                "200 OK",
                "",
                r#"{"code":true,"data":{"object":"token_usage","unlimited_quota":true}}"#,
            ),
            (
                "/relay/api/status",
                "200 OK",
                "",
                r#"{"data":{"quota_per_unit":1000,"quota_display_type":"CNY","usd_exchange_rate":7.2}}"#,
            ),
            (
                "/relay/api/log/token",
                "200 OK",
                "",
                r#"{"data":{"items":[{"type":5,"other":{"group_ratio":9}},{"type":2,"other":"{\"group_ratio\":0.8,\"model_ratio\":3}"},{"type":2,"other":{"group_ratio":1.5}}]}}"#,
            ),
            (
                "/relay/api/user/self",
                "200 OK",
                "",
                r#"{"success":true,"data":{"quota":2500}}"#,
            ),
        ]);
        let access = AccountAccess {
            user_id: "33".into(),
            token: "fixture-account".into(),
        };
        let info = fetch(&format!("{base}/relay/v1"), "fixture-key", Some(&access)).unwrap();
        job.join().unwrap();
        assert!(info.source == Source::NewApi);
        assert_eq!(info.multiplier, Some(0.8));
        let balance = info.balance.unwrap();
        assert!(balance.kind == BalanceKind::Wallet);
        assert!((balance.amount.unwrap() - 18.0).abs() < 1e-10);
        assert_eq!(balance.unit, "CNY");
        for (path, headers) in headers.try_iter() {
            if path.ends_with("/user/self") {
                assert!(headers.contains("authorization: bearer fixture-account"));
                assert!(headers.contains("new-api-user: 33"));
                assert!(!headers.contains("x-api-key:"));
            } else if path.ends_with("/status") {
                assert!(!headers.contains("authorization:"));
            } else {
                assert!(headers.contains("authorization: bearer fixture-key"));
                assert!(!headers.contains("fixture-account"));
            }
        }
    }

    #[test]
    fn defaults_to_usd_and_never_turns_an_unlimited_key_into_zero_balance() {
        let balance = newapi_balance(
            &json!({"total_available": 500000, "total_granted": 1000000}),
            None,
        );
        assert_eq!(balance.amount, Some(1.0));
        assert_eq!(balance.limit, Some(2.0));
        let balance = newapi_balance(
            &json!({"unlimited_quota": true, "total_available": 0}),
            None,
        );
        assert!(balance.kind == BalanceKind::UnlimitedKey);
        assert_eq!(balance.amount, None);
        assert_eq!(newapi_multiplier(&json!({"data": []})), None);
    }

    #[test]
    fn blocks_redirect_to_a_different_port() {
        let destination = TcpListener::bind("127.0.0.1:0").unwrap();
        destination.set_nonblocking(true).unwrap();
        let location: &'static str = Box::leak(
            format!(
                "Location: http://{}/capture\r\n",
                destination.local_addr().unwrap()
            )
            .into_boxed_str(),
        );
        let (base, headers, job) = mock(&[("/start", "302 Found", location, "")]);
        let client = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(2))
            .build();
        assert_eq!(
            get_json(
                &client,
                Url::parse(&format!("{base}/start")).unwrap(),
                Some("fixture-key"),
                None
            ),
            Err(FetchError::Unsupported)
        );
        job.join().unwrap();
        assert!(headers.recv().unwrap().1.contains("fixture-key"));
        assert_eq!(
            destination.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
