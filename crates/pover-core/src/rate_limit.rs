//! Client side of the trade site's rate limits. Every answer carries the rules (`X-Rate-Limit-Ip:
//! 5:10:60,15:60:300` = 5 requests per 10 s, else 60 s of restriction) and where we stand
//! (`X-Rate-Limit-Ip-State: 1:10:0,...`). Requests wait until they fit every rule, one under the maximum
//! to stay clear of the edge, and stop entirely while the site says we are restricted.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub max: u32,
    pub period: Duration,
}

/// "5:10:60,15:60:300" → [(5, 10 s, 60), (15, 60 s, 300)] (the third number is the penalty or the restriction).
fn triples(text: &str) -> Vec<(u32, u64, u64)> {
    text.split(',')
        .filter_map(|part| {
            let mut it = part.trim().split(':').map(|n| n.trim().parse::<u64>().ok());
            Some((it.next()?? as u32, it.next()??, it.next()??))
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct RateLimiter {
    rules: Vec<Rule>,
    hits: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl RateLimiter {
    /// Starts with known rules until the site sends its own.
    pub fn new(rules: &str) -> Self {
        let mut l = Self { rules: Vec::new(), hits: VecDeque::new(), blocked_until: None };
        l.set_rules(rules);
        l
    }

    fn set_rules(&mut self, text: &str) {
        let rules: Vec<Rule> = triples(text)
            .into_iter()
            .filter(|(max, period, _)| *max > 0 && *period > 0)
            .map(|(max, period, _)| Rule { max, period: Duration::from_secs(period) })
            .collect();
        if !rules.is_empty() {
            self.rules = rules;
        }
    }

    fn longest(&self) -> Duration {
        self.rules.iter().map(|r| r.period).max().unwrap_or(Duration::from_secs(60))
    }

    /// How long to wait before the next request may go.
    pub fn wait(&self, now: Instant) -> Duration {
        let mut wait = self.blocked_until.map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
        for rule in &self.rules {
            let limit = if rule.max > 2 { rule.max - 1 } else { rule.max } as usize;
            let in_window: Vec<&Instant> =
                self.hits.iter().filter(|t| now.saturating_duration_since(**t) < rule.period).collect();
            if in_window.len() >= limit {
                // The oldest hits must leave the window first.
                let oldest = in_window[in_window.len() - limit];
                wait = wait.max((*oldest + rule.period).saturating_duration_since(now));
            }
        }
        wait
    }

    /// A request went out.
    pub fn record(&mut self, now: Instant) {
        self.hits.push_back(now);
        let keep = self.longest();
        while self.hits.front().is_some_and(|t| now.saturating_duration_since(*t) >= keep) {
            self.hits.pop_front();
        }
    }

    /// Reads the rule and state headers of an answer. The state also catches requests made before we
    /// started counting (an earlier run of the app).
    pub fn update(&mut self, rules: Option<&str>, state: Option<&str>, now: Instant) {
        if let Some(r) = rules {
            self.set_rules(r);
        }
        let Some(state) = state else { return };
        for (count, period, restricted) in triples(state) {
            if restricted > 0 {
                self.restrict(Duration::from_secs(restricted), now);
            }
            let period = Duration::from_secs(period);
            let seen = self.hits.iter().filter(|t| now.saturating_duration_since(**t) < period).count() as u32;
            for _ in seen..count {
                self.hits.push_back(now);
            }
        }
    }

    /// The site refused a request (429) or said we are restricted: nothing goes out until then.
    pub fn restrict(&mut self, for_how_long: Duration, now: Instant) {
        let until = now + for_how_long;
        if self.blocked_until.is_none_or(|t| t < until) {
            self.blocked_until = Some(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_window() {
        let t0 = Instant::now();
        let mut l = RateLimiter::new("5:10:60");
        // One under the maximum: 4 requests in 10 s.
        for i in 0..4 {
            assert_eq!(l.wait(t0 + Duration::from_millis(i)), Duration::ZERO);
            l.record(t0 + Duration::from_millis(i));
        }
        let w = l.wait(t0 + Duration::from_secs(1));
        assert_eq!(w, Duration::from_secs(9));
        assert_eq!(l.wait(t0 + Duration::from_secs(10)), Duration::ZERO);
    }

    #[test]
    fn follows_the_site_headers() {
        let t0 = Instant::now();
        let mut l = RateLimiter::new("5:10:60");
        l.update(Some("12:4:10,16:12:300"), Some("11:4:0,11:12:0"), t0);
        assert!(l.wait(t0) > Duration::ZERO);
        l.restrict(Duration::from_secs(30), t0);
        assert_eq!(l.wait(t0), Duration::from_secs(30));
        let mut l = RateLimiter::new("5:10:60");
        l.update(None, Some("1:10:45"), t0);
        assert_eq!(l.wait(t0), Duration::from_secs(45));
        assert_eq!(triples("5:10:60, 15:60:300").len(), 2);
        assert!(triples("bad").is_empty());
    }
}
