//! API-equivalent cost estimate from per-message token usage.
//!
//! Claude Code writes an exact `cost-state` record only when a session ends, so running sessions
//! and per-day totals are estimated from `message.usage`. Prices are USD per million tokens, from
//! <https://platform.claude.com/docs/en/about-claude/pricing> (checked 2026-12-10). Unknown models
//! fall back to Opus 5.5 rates.

use serde_json::Value;

use super::count;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
    pub cache_read: f64,
    pub output: f64,
}

const fn p(
    input: f64,
    cache_write_5m: f64,
    cache_write_1h: f64,
    cache_read: f64,
    output: f64,
) -> Price {
    Price {
        input,
        cache_write_5m,
        cache_write_1h,
        cache_read,
        output,
    }
}

/// Ordered: the first substring match wins, so more specific ids come first.
pub const PRICES: &[(&str, Price)] = &[
    ("fable-5-2", p(8.0, 10.0, 16.0, 0.20, 40.0)),
    ("mythos-5-2", p(8.0, 10.0, 16.0, 0.20, 40.0)),
    ("fable-5-1", p(10.0, 12.5, 20.0, 0.25, 50.0)),
    ("mythos-5-1", p(10.0, 12.5, 20.0, 0.25, 50.0)),
    ("fable-5", p(10.0, 12.5, 20.0, 1.0, 50.0)),
    ("mythos-5", p(10.0, 12.5, 20.0, 1.0, 50.0)),
    ("opus-5-5", p(4.0, 5.0, 8.0, 0.20, 20.0)),
    ("opus-5", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    ("opus-4-1", p(15.0, 18.75, 30.0, 1.50, 75.0)),
    ("opus-4-2025", p(15.0, 18.75, 30.0, 1.50, 75.0)), // Claude Opus 4 (dated id)
    ("opus-4", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    ("sonnet-5-5", p(2.0, 2.5, 4.0, 0.10, 10.0)),
    ("sonnet-5", p(2.0, 2.5, 4.0, 0.20, 10.0)),
    ("sonnet-4", p(3.0, 3.75, 6.0, 0.30, 15.0)),
    ("haiku-4", p(1.0, 1.25, 2.0, 0.10, 5.0)),
];
pub const HAIKU_5_5_SHORT: Price = p(0.10, 0.125, 0.20, 0.01, 0.50);
pub const HAIKU_5_5_LONG: Price = p(0.50, 0.625, 1.0, 0.05, 2.50);
pub const DEFAULT: Price = p(4.0, 5.0, 8.0, 0.20, 20.0);

pub fn price_for(model: Option<&str>, prompt_tokens: u64) -> Price {
    let m = model.unwrap_or("").to_lowercase();
    if m.contains("haiku-5") {
        return if prompt_tokens > 100_000 {
            HAIKU_5_5_LONG
        } else {
            HAIKU_5_5_SHORT
        };
    }
    PRICES
        .iter()
        .find(|(k, _)| m.contains(k))
        .map_or(DEFAULT, |(_, p)| *p)
}

/// Estimated USD cost of one API message from its `usage` block.
pub fn message_cost(model: Option<&str>, usage: &Value) -> f64 {
    let inp = count(usage, "input_tokens");
    let out = count(usage, "output_tokens");
    let read = count(usage, "cache_read_input_tokens");
    let write = count(usage, "cache_creation_input_tokens");
    let (mut w5, mut w1) = (0, 0);
    if let Some(cc) = usage.get("cache_creation").filter(|v| v.is_object()) {
        w5 = count(cc, "ephemeral_5m_input_tokens");
        w1 = count(cc, "ephemeral_1h_input_tokens");
    }
    if w5 + w1 == 0 {
        w5 = write;
    }
    let p = price_for(model, inp + read + w5 + w1);
    let f = |n: u64| n as f64;
    (f(inp) * p.input
        + f(w5) * p.cache_write_5m
        + f(w1) * p.cache_write_1h
        + f(read) * p.cache_read
        + f(out) * p.output)
        / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn specific_ids_win_and_haiku_5_depends_on_prompt_size() {
        assert_eq!(
            price_for(Some("claude-opus-5-5"), 0),
            p(4.0, 5.0, 8.0, 0.20, 20.0)
        );
        assert_eq!(price_for(Some("claude-opus-4-1-2025"), 0).input, 15.0);
        assert_eq!(price_for(Some("claude-haiku-5-5"), 200_000), HAIKU_5_5_LONG);
        assert_eq!(price_for(None, 0), DEFAULT);
    }

    #[test]
    fn split_cache_writes_use_their_own_rates() {
        let u = json!({"input_tokens": 1_000_000, "cache_creation": {"ephemeral_1h_input_tokens": 1_000_000}});
        assert!((message_cost(Some("claude-opus-5-5"), &u) - 12.0).abs() < 1e-9);
    }
}
