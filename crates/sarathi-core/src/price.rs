// SPDX-License-Identifier: Apache-2.0
//! What a model's tokens cost, so the built-in callers can report the cost of an answer.

use sarathi_protocol::Usage;

/// The price of one model, in micro-dollars per million tokens: $3 per million tokens is `3_000_000`.
///
/// Sarathi ships no price list. Take the numbers from the provider and give them to the caller
/// (`AnthropicCaller::with_price`, `OpenAiCaller::with_price`); [`crate::Limits::max_cost_micros`] needs them, since
/// an answer without a cost counts as free.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    /// Input neither read from nor written to the prompt cache.
    pub input: u64,
    /// Output, thinking included.
    pub output: u64,
    /// Input read from the prompt cache.
    pub cached_input: u64,
    /// Input written to the prompt cache.
    pub cache_write: u64,
}

impl Price {
    /// A price for input and output. Cached input and cache writes are priced as input until
    /// [`Price::with_cached_input`] and [`Price::with_cache_write`] say otherwise.
    pub fn new(input: u64, output: u64) -> Self {
        Price {
            input,
            output,
            cached_input: input,
            cache_write: input,
        }
    }

    /// The same price with another one for input read from the prompt cache.
    #[must_use]
    pub fn with_cached_input(mut self, cached_input: u64) -> Self {
        self.cached_input = cached_input;
        self
    }

    /// The same price with another one for input written to the prompt cache. Anthropic charges more for a write than
    /// for uncached input, so set it when the prompt cache is on.
    #[must_use]
    pub fn with_cache_write(mut self, cache_write: u64) -> Self {
        self.cache_write = cache_write;
        self
    }

    /// What `usage` costs in micro-dollars, rounded up, so many small calls still reach a spend cap.
    pub fn cost_micros(&self, usage: &Usage) -> u64 {
        let part = |tokens: u64, price: u64| u128::from(tokens) * u128::from(price);
        let total = [
            part(usage.input_tokens, self.input),
            part(usage.output_tokens, self.output),
            part(usage.cache_read_input_tokens, self.cached_input),
            part(usage.cache_creation_input_tokens, self.cache_write),
        ]
        .into_iter()
        .fold(0, u128::saturating_add);
        u64::try_from(total.div_ceil(1_000_000)).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: u64, output: u64, read: u64, written: u64) -> Usage {
        let mut u = Usage::default();
        u.input_tokens = input;
        u.output_tokens = output;
        u.cache_read_input_tokens = read;
        u.cache_creation_input_tokens = written;
        u
    }

    #[test]
    fn every_kind_of_token_has_its_price() {
        let p = Price::new(3_000_000, 15_000_000)
            .with_cached_input(300_000)
            .with_cache_write(3_750_000);
        assert_eq!(p.cost_micros(&usage(1_000, 0, 0, 0)), 3_000);
        assert_eq!(p.cost_micros(&usage(0, 1_000, 0, 0)), 15_000);
        assert_eq!(p.cost_micros(&usage(0, 0, 1_000, 0)), 300);
        assert_eq!(p.cost_micros(&usage(0, 0, 0, 1_000)), 3_750);
        assert_eq!(p.cost_micros(&usage(1_000, 1_000, 1_000, 1_000)), 22_050);
    }

    #[test]
    fn cache_tokens_without_a_price_cost_what_input_costs() {
        let p = Price::new(2_000_000, 0);
        assert_eq!(p.cost_micros(&usage(0, 0, 10, 5)), 30);
    }

    #[test]
    fn a_fraction_rounds_up_and_nothing_costs_nothing() {
        let p = Price::new(100_000, 100_000);
        assert_eq!(p.cost_micros(&usage(1, 0, 0, 0)), 1);
        assert_eq!(p.cost_micros(&usage(10, 1, 0, 0)), 2);
        assert_eq!(p.cost_micros(&Usage::default()), 0);
    }

    #[test]
    fn a_cost_over_the_largest_number_stays_there() {
        let p = Price::new(u64::MAX, u64::MAX);
        let most = usage(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
        assert_eq!(p.cost_micros(&most), u64::MAX);
    }
}
