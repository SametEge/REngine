//! Local, non-secret identities. Profile names are display labels, never vault addresses.
use super::{Account, Error, Provider, chat, http, vault};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// UTC seconds since the Unix epoch.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
/// Render a persisted UTC instant in the operating system time zone.
pub fn local(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}
/// A rate window or provider-reported credit budget.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Window {
    /// Scope and unit, never a provider-supplied name.
    pub label: String,
    /// Usage in the reported interval.
    pub used: Option<f64>,
    /// Remaining units, when known.
    pub remaining: Option<f64>,
    /// Absolute UTC reset, only when provided.
    pub reset: Option<i64>,
    /// True for spending caps, false for rate buckets.
    pub budget: bool,
}
/// Report for one credential. No response bodies or authorization headers.
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    /// Last successful observation, UTC.
    pub updated: i64,
    /// Independent windows.
    pub windows: Vec<Window>,
    /// Last measured request tokens, separate from quotas.
    pub tokens: Option<u64>,
    /// Official rate-limit retry hint.
    pub retry_after: Option<i64>,
}
fn instant(v: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}
fn duration(s: &str) -> Option<i64> {
    let mut s = s;
    let mut ms = 0f64;
    while !s.is_empty() {
        let pos = s.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let n = s[..pos].parse::<f64>().ok()?;
        s = &s[pos..];
        let (unit, scale) = [("ms", 1.), ("s", 1000.), ("m", 60000.), ("h", 3600000.)]
            .into_iter()
            .find(|(u, _)| s.starts_with(u))?;
        ms += n * scale;
        s = &s[unit.len()..];
    }
    (0. < ms && ms <= 86_400_000.).then_some((ms / 1000.).ceil() as i64)
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite() && *n >= 0.)
}
fn period(v: &Value) -> &'static str {
    match v.as_str() {
        Some("daily") => "daily",
        Some("weekly") => "weekly",
        Some("monthly") => "monthly",
        _ => "total",
    }
}
impl Report {
    /// A zero rate bucket never represents a depleted paid plan.
    pub fn spent(&self) -> bool {
        self.windows
            .iter()
            .any(|w| w.budget && w.remaining == Some(0.))
    }
    /// Every exhausted budget must have a known replenishment time.
    pub fn reset(&self) -> Option<i64> {
        let mut at = None;
        for w in self
            .windows
            .iter()
            .filter(|w| w.budget && w.remaining == Some(0.))
        {
            at = Some(w.reset?.max(at.unwrap_or(0)));
        }
        at
    }
    /// Retry time for a temporary throttle only.
    pub fn rate_reset(&self) -> Option<i64> {
        self.retry_after
            .into_iter()
            .chain(
                self.windows
                    .iter()
                    .filter(|w| !w.budget && w.remaining == Some(0.))
                    .filter_map(|w| w.reset),
            )
            .max()
    }
    pub(super) fn headers(&mut self, p: Provider, h: &reqwest::header::HeaderMap) {
        let t = now();
        self.updated = t;
        let get = |s: &str| h.get(s)?.to_str().ok();
        self.retry_after = get("retry-after")
            .and_then(|x| x.parse::<u32>().ok())
            .map(|n| t + i64::from(n));
        for name in [
            "requests",
            "tokens",
            "input-tokens",
            "output-tokens",
            "project-tokens",
            "project-requests",
        ] {
            let field = |f: &str| match p {
                Provider::OpenAi => get(&format!("x-ratelimit-{f}-{name}")),
                Provider::Anthropic => get(&format!("anthropic-ratelimit-{name}-{f}")),
                _ => None,
            };
            let val = |key| field(key)?.parse::<u64>().ok().map(|n| n as f64);
            let remaining = val("remaining");
            let used = val("limit")
                .zip(remaining)
                .filter(|(a, b)| a >= b)
                .map(|(a, b)| a - b);
            let reset = field("reset").and_then(|s| {
                if p == Provider::OpenAi {
                    duration(s).map(|d| t + d)
                } else {
                    instant(&Value::from(s))
                }
            });
            if remaining.is_some() || reset.is_some() {
                self.windows.push(Window {
                    label: format!("Rate · {name}"),
                    used,
                    remaining,
                    reset,
                    budget: false,
                });
            }
        }
    }
    pub(super) fn router(&mut self, data: &Value) {
        let left = number(&data["limit_remaining"]);
        let used = number(&data["limit"])
            .zip(left)
            .map(|(n, l)| (n - l).max(0.));
        let budgets = data["budgets"].as_array().into_iter().flatten();
        for b in budgets.take(64) {
            let remaining = number(&b["remaining_usd"]);
            self.windows.push(Window {
                label: format!("Budget · {} USD", period(&b["reset_interval"])),
                used: number(&b["limit_usd"])
                    .zip(remaining)
                    .map(|(l, r)| (l - r).max(0.)),
                remaining,
                reset: instant(&b["resets_at"]),
                budget: true,
            });
        }
        if left.is_some()
            && !self.windows.iter().any(|w| {
                w.used == used
                    && w.remaining == left
                    && w.label.contains(period(&data["limit_reset"]))
            })
        {
            self.windows.push(Window {
                label: format!("Key · {} USD", period(&data["limit_reset"])),
                used,
                remaining: left,
                reset: None,
                budget: true,
            });
        }
        for (field, label) in [
            ("usage", "total"),
            ("usage_daily", "daily"),
            ("usage_weekly", "weekly"),
            ("usage_monthly", "monthly"),
        ] {
            if let Some(n) = number(&data[field]) {
                self.windows.push(Window {
                    label: format!("Key · {label} USD"),
                    used: Some(n),
                    remaining: None,
                    reset: None,
                    budget: true,
                });
            }
        }
    }
    pub(super) fn rejected_budget(&mut self, m: &Value) {
        self.windows.push(Window {
            label: "Budget · USD".into(),
            used: number(&m["spend_usd"]),
            remaining: Some(0.),
            reset: instant(&m["resets_at"]),
            budget: true,
        });
    }
    pub(super) fn credits(&mut self, data: &Value) {
        if let (Some(total), Some(used)) =
            (number(&data["total_credits"]), number(&data["total_usage"]))
        {
            self.windows.push(Window {
                label: "Account · USD".into(),
                used: Some(used),
                remaining: Some((total - used).max(0.)),
                reset: None,
                budget: true,
            });
        }
    }
}

/// Non-secret reference to an isolated OS credential.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Immutable local address, never derived from a token.
    pub id: Uuid,
    /// User-assigned label.
    pub name: String,
    /// Network protocol.
    pub provider: Provider,
    /// Last verified model.
    pub model: String,
    /// Explicitly nominated fallback destination.
    pub backup: bool,
    /// Latest snapshot.
    pub report: Report,
    /// Human-readable local status.
    pub state: String,
}
impl Profile {
    /// Allocate a fresh slot. Changing the name does not change the slot.
    pub fn new(name: String, provider: Provider, model: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            provider,
            model,
            backup: false,
            report: Report::default(),
            state: String::new(),
        }
    }
    /// Address the original single-account credential without copying its contents.
    pub fn original(p: Provider, model: String) -> Self {
        let mut row = Self::new(format!("{} · Original", p.label()), p, model);
        row.id = Uuid::from_u128(1 + p as u128);
        row
    }
    fn original_slot(&self) -> bool {
        self.id == Uuid::from_u128(1 + self.provider as u128)
    }
    async fn account(&self) -> Result<Account, Error> {
        let mut account = if self.original_slot() {
            vault::load(vault::Native, self.provider).await?
        } else {
            vault::load(vault::Slot(self.id), self.provider).await?
        };
        account.model.clone_from(&self.model);
        http::endpoint(&account)?;
        Ok(account)
    }
    /// Read the model catalog with this profile's credential only.
    pub async fn models(&self) -> Result<Vec<String>, Error> {
        if self.provider == Provider::Codex {
            return super::codex::models(self.id).await;
        }
        http::models(&self.account().await?).await
    }
    /// Start an isolated, interactive ChatGPT login via the official Codex client.
    pub async fn sign_in(name: String) -> Result<(Self, Vec<String>), Error> {
        let mut row = Self::new(name, Provider::Codex, String::new());
        let (models, report) = super::codex::login(row.id).await?;
        row.model = models.first().ok_or(Error::Model)?.clone();
        row.report = report;
        Ok((row, models))
    }
    /// Authorize a new user-controlled OpenRouter key with PKCE and save it in its own slot.
    pub async fn router(name: String) -> Result<(Self, Vec<String>), Error> {
        let mut account = http::router_login().await?;
        let models = http::models(&account).await?;
        account.model = models.first().ok_or(Error::Model)?.clone();
        let row = Self::new(name, Provider::OpenRouter, account.model.clone())
            .add(account)
            .await?;
        Ok((row, models))
    }
    /// Read-only access and usage check.
    pub async fn check(&self) -> Result<Report, Error> {
        if self.provider == Provider::Codex {
            return super::codex::check(self).await;
        }
        http::inspect(&self.account().await?).await
    }
    /// Remove this slot only.
    pub async fn forget(&self) -> Result<(), Error> {
        if self.provider == Provider::Codex {
            return super::codex::logout(self.id).await;
        }
        if self.original_slot() {
            vault::disconnect(vault::Native, self.provider).await
        } else {
            vault::disconnect(vault::Slot(self.id), self.provider).await
        }
    }
    /// Probe and store in an independent keyring entry.
    pub async fn add(mut self, account: Account) -> Result<Self, Error> {
        if self.provider != account.provider
            || self.model != account.model
            || (account.key.len() >= 8 && self.name.contains(&account.key))
        {
            return Err(Error::Settings);
        }
        self.report = http::inspect(&account).await?;
        vault::store(vault::Slot(self.id), account).await?;
        Ok(self)
    }
    /// Send one chat request with this exact slot and collect safe response metadata.
    pub async fn send(
        &self,
        prompt: &str,
        scene: &rengine_core::ProjectSnapshot,
        context: &chat::Context,
        emit: impl FnMut(&str),
        report: &mut Report,
    ) -> Result<chat::Answer, Error> {
        if self.provider == Provider::Codex {
            return super::codex::send(self, prompt, scene, context, emit, report).await;
        }
        let a = self.account().await?;
        http::measured(
            http::endpoint(&a)?,
            &a,
            prompt,
            scene,
            context,
            emit,
            report,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rate_headers_stay_separate_from_credit_windows_and_missing_values() {
        let mut report = Report::default();
        assert!(report.windows.is_empty() && report.reset().is_none());
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, v) in [
            ("x-ratelimit-limit-tokens", "250"),
            ("x-ratelimit-remaining-tokens", "0"),
            ("x-ratelimit-reset-tokens", "1m2s"),
            ("x-ratelimit-remaining-requests", "3"),
        ] {
            headers.insert(name, reqwest::header::HeaderValue::from_static(v));
        }
        report.headers(Provider::OpenAi, &headers);
        assert_eq!(report.windows.len(), 2);
        assert_eq!(report.rate_reset(), Some(report.updated + 62));
        assert!(!report.spent());
        assert_eq!(duration("5ms"), Some(1));
        assert_eq!(duration("tomorrow"), None);
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(
            "anthropic-ratelimit-requests-reset",
            reqwest::header::HeaderValue::from_static("2025-01-01T03:00:00+03:00"),
        );
        report.headers(Provider::Anthropic, &h);
        assert_eq!(report.windows[2].reset, Some(1735689600));
        assert!(!local(1735689600).is_empty());
    }
    #[test]
    fn router_uses_reported_daily_and_weekly_spend_and_does_not_guess_resets() {
        let mut report = Report::default();
        report.router(&json!({"usage":99,"usage_weekly":6,"usage_daily":3,"limit_remaining":4,"limit":10,"limit_reset":"weekly","budgets":[
        {"limit_usd":3,"remaining_usd":0,"reset_interval":"daily","resets_at":"2025-01-01T00:00:00Z"},
        {"limit_usd":10,"remaining_usd":4,"reset_interval":"weekly","resets_at":null}]}));
        assert_eq!(report.windows[1].used, Some(6.));
        assert_eq!(report.windows[1].remaining, Some(4.));
        assert_eq!(report.reset(), Some(1735689600));
        report.credits(&json!({"total_usage":10,"total_credits":10}));
        assert!(report.spent() && report.reset().is_none());
        let mut unknown = Report::default();
        unknown.router(&json!({"usage":0,"limit":null,"limit_remaining":null}));
        assert!(unknown.windows.iter().all(|w| w.remaining.is_none()));
        assert!(!unknown.spent());
    }
}
