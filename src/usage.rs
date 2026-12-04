use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, OpenOptions},
    io::Write,
};

use anyhow::Result;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::AppConfig;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache: u64,
    pub output: u64,
}

impl Tokens {
    pub fn total(self) -> u64 {
        self.input
            .saturating_add(self.cache)
            .saturating_add(self.output)
    }

    pub fn add(&mut self, rhs: Self) {
        self.input = self.input.saturating_add(rhs.input);
        self.cache = self.cache.saturating_add(rhs.cache);
        self.output = self.output.saturating_add(rhs.output);
    }

    pub fn reported(value: &Value) -> Option<Self> {
        let number = |keys: &[&str]| keys.iter().find_map(|key| value.get(key)?.as_u64());
        let input = number(&[
            "inputTokens",
            "input_tokens",
            "prompt_tokens",
            "promptTokens",
        ])?;
        let output = number(&[
            "outputTokens",
            "output_tokens",
            "completion_tokens",
            "completionTokens",
        ])?;
        if let Some(cache) = number(&["cache_read_input_tokens"]) {
            return Some(Self {
                input,
                cache,
                output,
            });
        }
        let cache = number(&[
            "cache_read_tokens",
            "cacheReadTokens",
            "cachedReadTokens",
            "cachedInputTokens",
            "cached_input_tokens",
            "cached_tokens",
        ])
        .or_else(|| {
            value
                .pointer("/prompt_tokens_details/cached_tokens")?
                .as_u64()
        })
        .or_else(|| {
            value
                .pointer("/input_tokens_details/cached_tokens")?
                .as_u64()
        })
        .unwrap_or_default()
        .min(input);
        Some(Self {
            input: input - cache,
            cache,
            output,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub cache: f64,
    pub output: f64,
}

impl Rates {
    pub fn estimate(self, tokens: Tokens, multiplier: f64) -> f64 {
        (tokens.input as f64 * self.input
            + tokens.cache as f64 * self.cache
            + tokens.output as f64 * self.output)
            * multiplier
            / 1_000_000.0
    }

    /// Global on-demand rates in USD per million, from docs.grok.com/developers/pricing.
    pub fn official_grok(model: &str, prompt_tokens: u64) -> Option<Self> {
        let model = model.trim().rsplit('/').next()?.to_ascii_lowercase();
        let long = prompt_tokens >= 200_000;
        let (input, cache, output) = match model.as_str() {
            "grok-4.7" | "grok-4.7-latest" | "grok-4.6" | "grok-4.6-latest" => (2.0, 0.50, 6.0),
            "grok-4.5" | "grok-4.5-latest" => (2.0, 0.30, 6.0),
            "grok-4.3" | "grok-4.3-latest" | "grok-4.20" | "grok-4.20-0309"
            | "grok-4.20-0309-reasoning" | "grok-4.20-reasoning" | "grok-4.20-reasoning-latest"
            | "grok-4.20-0309-non-reasoning" | "grok-4.20-non-reasoning" | "grok-4.20-non-reasoning-latest"
            | "grok-4.20-multi-agent-0309" | "grok-4.20-multi-agent" | "grok-4.20-multi-agent-latest" => (1.25, 0.20, 2.50),
            "grok-4.7-fast" => return Some(if long {
                Self { input: 6.0, cache: 1.50, output: 18.0 }
            } else {
                Self { input: 4.0, cache: 1.0, output: 12.0 }
            }),
            _ => return None,
        };
        let tier = if long { 2.0 } else { 1.0 };
        Some(Self { input: input * tier, cache: cache * tier, output: output * tier })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Success,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub at: DateTime<Utc>,
    pub provider_id: String,
    pub provider: String,
    pub model: String,
    pub tokens: Option<Tokens>,
    pub millis: u64,
    pub outcome: Outcome,
    pub cost: Option<f64>,
    pub multiplier: f64,
}

pub struct Ledger {
    pub requests: Vec<Request>,
    pub revision: u64,
}

impl Ledger {
    pub fn load() -> Result<Self> {
        let path = AppConfig::config_dir()?.join("usage.jsonl");
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err.into()),
        };
        let requests = raw
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        Ok(Self {
            requests,
            revision: 0,
        })
    }

    pub fn record(&mut self, request: Request) -> Result<()> {
        let result = (|| {
            let path = AppConfig::config_dir()?.join("usage.jsonl");
            let mut bytes = serde_json::to_vec(&request)?;
            bytes.push(b'\n');
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?
                .write_all(&bytes)?;
            Ok(())
        })();
        self.requests.push(request);
        self.revision = self.revision.wrapping_add(1);
        result
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    Today,
    Week,
    #[default]
    Month,
    All,
}

impl Range {
    pub fn start(self, today: NaiveDate) -> Option<NaiveDate> {
        let days = match self {
            Self::Today => 0,
            Self::Week => 6,
            Self::Month => 29,
            Self::All => return None,
        };
        today.checked_sub_days(Days::new(days))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeatRange {
    #[default]
    Recent,
    Month,
    Year,
}

impl HeatRange {
    pub fn start(self, today: NaiveDate) -> NaiveDate {
        match self {
            Self::Recent => today - Days::new(29),
            Self::Month => today.with_day(1).unwrap_or(today),
            Self::Year => NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap_or(today),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub tokens: Tokens,
    pub metered: u64,
    pub calls: u64,
    pub failed: u64,
    pub succeeded: u64,
    pub priced: u64,
    pub cost: f64,
    pub millis: u64,
}

impl Totals {
    fn add(&mut self, request: &Request) {
        self.calls += 1;
        self.failed += u64::from(request.outcome == Outcome::Failed);
        self.succeeded += u64::from(request.outcome == Outcome::Success);
        self.millis = self.millis.saturating_add(request.millis);
        if let Some(tokens) = request.tokens {
            self.tokens.add(tokens);
            self.metered += 1;
        }
        if let Some(cost) = request.cost {
            self.cost += cost;
            self.priced += 1;
        }
    }

    pub fn cache_hit(&self) -> Option<f64> {
        let input = self.tokens.input.saturating_add(self.tokens.cache);
        (input > 0).then(|| self.tokens.cache as f64 / input as f64)
    }
}

#[derive(Default)]
pub struct Analytics {
    pub total: Totals,
    pub days: BTreeMap<NaiveDate, Totals>,
    pub all_days: BTreeMap<NaiveDate, Totals>,
    pub providers: HashMap<String, (String, Totals)>,
    pub models: HashMap<String, Totals>,
    pub requests: Vec<usize>,
}

impl Analytics {
    pub fn calculate(requests: &[Request], range: Range, today: NaiveDate) -> Self {
        let mut out = Self::default();
        let start = range.start(today);
        for (index, request) in requests.iter().enumerate() {
            let day = request.at.with_timezone(&Local).date_naive();
            if day > today {
                continue;
            }
            out.all_days.entry(day).or_default().add(request);
            if start.is_some_and(|start| day < start) {
                continue;
            }
            out.total.add(request);
            out.days.entry(day).or_default().add(request);
            let provider = out
                .providers
                .entry(request.provider_id.clone())
                .or_insert_with(|| (request.provider.clone(), Totals::default()));
            provider.1.add(request);
            out.models
                .entry(request.model.clone())
                .or_default()
                .add(request);
            out.requests.push(index);
        }
        out.requests
            .sort_unstable_by_key(|&index| std::cmp::Reverse(requests[index].at));
        out
    }
}

pub fn shares(models: &HashMap<String, Totals>, by_tokens: bool) -> Vec<(&str, &Totals, f64)> {
    let weight = |totals: &Totals| {
        if by_tokens {
            totals.tokens.total()
        } else {
            totals.calls
        }
    };
    let total = models
        .values()
        .map(|entry| weight(entry) as f64)
        .sum::<f64>();
    let mut sorted: Vec<_> = models
        .iter()
        .filter(|(_, stats)| weight(stats) > 0)
        .collect();
    sorted.sort_unstable_by(|a, b| weight(b.1).cmp(&weight(a.1)).then(a.0.cmp(b.0)));
    sorted
        .into_iter()
        .map(|(name, stats)| (name.as_str(), stats, weight(stats) as f64 / total))
        .collect()
}

pub fn balance(
    baseline: Option<f64>,
    at: DateTime<Utc>,
    id: &str,
    requests: &[Request],
) -> Option<f64> {
    Some(
        baseline?
            - requests
                .iter()
                .filter(|entry| entry.provider_id == id && entry.at >= at)
                .filter_map(|entry| entry.cost)
                .sum::<f64>(),
    )
}

pub fn demo(today: NaiveDate) -> Vec<Request> {
    let mut data = Vec::new();
    let vendors = [
        ("demo-jo", "JOJO", 0.5, "grok-4.6"),
        ("demo-ca", "ccccccAPI", 1.0, "claude-sonnet-4.6"),
        ("demo-xa", "xAI", 1.5, "grok-4.1-fast"),
        ("demo-jo", "JOJO", 0.5, "gpt-5.4"),
    ];
    let rates = Rates {
        input: 1.35,
        cache: 0.13,
        output: 5.60,
    };
    for day in (0_u64..240).rev() {
        if day % 13 == 4 || (day > 35 && day % 4 == 2) {
            continue;
        }
        let date = today - Days::new(day);
        let count = 65 + (day * 37 + day * day * 3) % 132;
        for index in 0..count {
            let (id, provider, multiplier, model) = vendors[((index + day) % 4) as usize];
            let cache = 125_000 + (day * 17_003 + index * 7_543) % 2_200_000;
            let tokens = Tokens {
                input: 11_000 + (day * 403 + index * 571) % 220_000,
                cache,
                output: 6_000 + (day * 353 + index * 523) % 110_000,
            };
            let failed = (day + index * 3) % 37 < 2;
            if let Some(at) = Local
                .with_ymd_and_hms(
                    date.year(),
                    date.month(),
                    date.day(),
                    9 + (index % 10) as u32,
                    (index % 60) as u32,
                    0,
                )
                .single()
            {
                data.push(Request {
                    at: at.to_utc(),
                    provider_id: id.into(),
                    provider: provider.into(),
                    model: model.into(),
                    tokens: (!failed).then_some(tokens),
                    millis: 1100 + (day * 1139 + index * 631) % 54_000,
                    outcome: if failed {
                        Outcome::Failed
                    } else {
                        Outcome::Success
                    },
                    cost: (!failed).then(|| rates.estimate(tokens, multiplier)),
                    multiplier,
                });
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grok_price_uses_cache_and_long_context_before_provider_multiplier() {
        let tokens = Tokens { input: 100_000, cache: 100_000, output: 10_000 };
        let tier = Rates::official_grok("relay/grok-4.6", tokens.input + tokens.cache).unwrap();
        assert!((tier.estimate(tokens, 0.5) - 0.31).abs() < 1e-10);
        assert_eq!(Rates::official_grok("grok-4.6", 199_999).unwrap().cache, 0.50);
        assert!(Rates::official_grok("unknown-model", 0).is_none());
    }
    use serde_json::json;

    #[test]
    fn token_fields_and_multiplier_avoid_double_billing_cache() {
        let usage = Tokens::reported(&json!({"input_tokens":100, "output_tokens":10,
            "input_tokens_details":{"cached_tokens":75}}))
        .unwrap();
        assert_eq!(
            usage,
            Tokens {
                input: 25,
                cache: 75,
                output: 10
            }
        );
        let anthropic = Tokens::reported(&json!({"input_tokens":25, "output_tokens":10,
            "cache_read_input_tokens":75}))
        .unwrap();
        assert_eq!(usage, anthropic);
        assert_eq!(Tokens::reported(&json!({"used":5000,"size":32768})), None);
        let rate = Rates {
            input: 2.0,
            cache: 1.0,
            output: 5.0,
        };
        assert!((rate.estimate(usage, 1.5) - 0.0002625).abs() < 1e-9);
    }

    #[test]
    fn range_aggregation_heat_dates_and_shares() {
        let date = NaiveDate::from_ymd_opt(2024, 3, 5).unwrap();
        assert_eq!(HeatRange::Recent.start(date).to_string(), "2024-02-05");
        assert_eq!(HeatRange::Month.start(date).to_string(), "2024-03-01");
        assert_eq!(HeatRange::Year.start(date).to_string(), "2024-01-01");
        let data = demo(date);
        let today = Analytics::calculate(&data, Range::Today, date);
        let week = Analytics::calculate(&data, Range::Week, date);
        assert_eq!(today.days.len(), 1);
        assert_eq!(today.total.calls, today.days[&date].calls);
        assert!(week.total.calls > today.total.calls && week.days.len() <= 7);
        assert_eq!(week.all_days.len(), today.all_days.len());
        for weighted in [false, true] {
            let shares = shares(&week.models, weighted);
            assert_eq!(shares.len(), 4);
            assert!((shares.iter().map(|item| item.2).sum::<f64>() - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn balance_uses_calibration_and_ignores_other_providers_and_unknown_costs() {
        let date = Utc::now();
        let request = Request {
            at: date,
            provider_id: "a".into(),
            provider: "A".into(),
            model: "test".into(),
            tokens: Some(Tokens {
                input: 10,
                cache: 0,
                output: 1,
            }),
            millis: 10,
            outcome: Outcome::Success,
            cost: Some(2.5),
            multiplier: 0.5,
        };
        let records = [
            request.clone(),
            Request {
                provider_id: "b".into(),
                ..request.clone()
            },
            Request {
                at: date - chrono::Duration::seconds(1),
                ..request.clone()
            },
            Request {
                cost: None,
                ..request
            },
        ];
        assert_eq!(balance(Some(50.0), date, "a", &records), Some(47.5));
        assert_eq!(balance(None, date, "a", &records), None);
    }
}
