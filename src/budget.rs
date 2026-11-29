use crate::error::{EgroupError, Result};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::time::{Instant, sleep_until};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchBudget {
    pub max_pages: usize,
    pub max_requests: usize,
    pub max_bytes: usize,
    pub rate_limit_per_sec: Option<NonZeroU32>,
}

impl Default for FetchBudget {
    fn default() -> Self {
        Self {
            max_pages: 50,
            max_requests: 50,
            max_bytes: 50 * 1024 * 1024, // 50 MiB cumulative across pages
            rate_limit_per_sec: NonZeroU32::new(10),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetUsage {
    pub pages_fetched: usize,
    pub requests_made: usize,
    pub bytes_received: usize,
}

#[derive(Debug)]
pub struct BudgetTracker {
    budget: FetchBudget,
    pages_fetched: usize,
    requests_made: usize,
    bytes_received: usize,
    next_allowed_at: Option<Instant>,
}

impl BudgetTracker {
    pub fn new(budget: FetchBudget) -> Self {
        Self {
            budget,
            pages_fetched: 0,
            requests_made: 0,
            bytes_received: 0,
            next_allowed_at: None,
        }
    }

    pub fn budget(&self) -> &FetchBudget {
        &self.budget
    }

    pub fn usage(&self) -> BudgetUsage {
        BudgetUsage {
            pages_fetched: self.pages_fetched,
            requests_made: self.requests_made,
            bytes_received: self.bytes_received,
        }
    }

    pub fn ensure_page_capacity(&self) -> Result<()> {
        if self.pages_fetched >= self.budget.max_pages {
            return Err(EgroupError::BudgetExceeded {
                kind: format!("max_pages ({})", self.budget.max_pages),
            });
        }
        Ok(())
    }

    pub async fn acquire_network_request(&mut self) -> Result<()> {
        self.ensure_page_capacity()?;

        if self.requests_made >= self.budget.max_requests {
            return Err(EgroupError::BudgetExceeded {
                kind: format!("max_requests ({})", self.budget.max_requests),
            });
        }

        if self.budget.max_bytes == 0 || self.bytes_received >= self.budget.max_bytes {
            return Err(EgroupError::BudgetExceeded {
                kind: format!("max_bytes ({})", self.budget.max_bytes),
            });
        }

        if let Some(rps) = self.budget.rate_limit_per_sec {
            let min_interval = Duration::from_secs_f64(1.0 / f64::from(rps.get()));
            let now = Instant::now();
            if let Some(next_at) = self.next_allowed_at
                && now < next_at
            {
                sleep_until(next_at).await;
            }
            self.next_allowed_at = Some(Instant::now() + min_interval);
        }

        self.requests_made += 1;
        Ok(())
    }

    pub fn record_network_response(&mut self, byte_len: usize) -> Result<()> {
        let new_bytes = self.bytes_received.saturating_add(byte_len);
        if new_bytes > self.budget.max_bytes {
            return Err(EgroupError::BudgetExceeded {
                kind: format!("max_bytes ({new_bytes} > {})", self.budget.max_bytes),
            });
        }
        self.bytes_received = new_bytes;
        self.pages_fetched += 1;
        Ok(())
    }

    pub fn record_cache_hit_page(&mut self) -> Result<()> {
        self.ensure_page_capacity()?;
        self.pages_fetched += 1;
        Ok(())
    }
}
