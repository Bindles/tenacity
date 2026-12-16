#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Retry loops with stop and wait policies shaped like Python's `tenacity`.
//!
//! [`retry_with_sleep`] is the testable core: it reports every planned sleep
//! duration to a caller-supplied closure instead of sleeping. [`retry`] is the
//! same loop with [`std::thread::sleep`].
//!
//! ```
//! use std::time::Duration;
//! use tenacity::{retry_with_sleep, RetryConfig, RetryOutcome, Stop, Wait};
//!
//! let config = RetryConfig::new()
//!     .stop(Stop::AfterAttempts(4))
//!     .wait(Wait::Fixed(Duration::from_millis(50)));
//! let mut calls = 0;
//! let mut sleeps = Vec::new();
//! let outcome = retry_with_sleep(
//!     &config,
//!     |_attempt| {
//!         calls += 1;
//!         if calls < 3 { Err("temporary") } else { Ok("done") }
//!     },
//!     |result| result.is_err(),
//!     |wait| sleeps.push(wait),
//! );
//! assert_eq!(outcome, RetryOutcome::Success { value: "done", attempts: 3 });
//! assert_eq!(sleeps, vec![Duration::from_millis(50), Duration::from_millis(50)]);
//! ```
//!
//! # Rules
//!
//! - Attempt numbers start at 1.
//! - After a result, `is_retryable(&result)` decides whether the loop may try
//!   again. A non-retryable result stops the loop at once, whatever the stop
//!   policy says.
//! - Stop policies: [`Stop::AfterAttempts`]`(n)` stops after attempt `n`
//!   (values `0` and `1` both mean a single attempt);
//!   [`Stop::AfterDelay`]`(limit)` stops once the total planned wait is at
//!   least `limit`; [`Stop::Never`] never stops.
//! - Wait policies: [`Wait::None`] sleeps zero; [`Wait::Fixed`] sleeps the
//!   same duration each time; [`Wait::Exponential`] returns the initial wait
//!   on the first retry and then multiplies the `previous` value passed to
//!   [`wait_duration`] by `multiplier`, capped at `max`. Inside the retry loop
//!   `previous` is the wait used before the current attempt (zero on the first
//!   retry), so an exponential policy with `initial = 100ms`,
//!   `multiplier = 2`, `max = 1s` plans `100ms`, `200ms`, `400ms`, `800ms`,
//!   `1s`, `1s`, ... `Stop::AfterDelay` compares against the total planned
//!   wait, not the single previous wait.
//!
//! # Limits
//!
//! - No random jitter and no wait policies other than `None`, `Fixed` and
//!   `Exponential`.
//! - No retry callbacks, logging hooks, async actions or cancellation tokens.
//! - `Stop::Never` never stops; pair it with a retry predicate that eventually
//!   returns `false` or with a bounded stop policy. `AfterDelay` with
//!   `Wait::None` and a positive limit never stops either, because the planned
//!   wait never grows.
//! - `AfterDelay` measures planned sleep time only; it does not measure how
//!   long the action itself takes.
//! - `retry` blocks the calling thread with [`std::thread::sleep`]. Use
//!   [`retry_with_sleep`] in async code to schedule the reported waits.

use std::time::Duration;

/// When the retry loop gives up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Stop once this many attempts have been made. `0` and `1` both allow a
    /// single attempt.
    AfterAttempts(u32),
    /// Stop once the total planned wait is at least this long. Checked before
    /// the next wait is computed, so the loop can sleep past the limit on its
    /// last retry.
    AfterDelay(Duration),
    /// Never stop because of the stop policy. The retry predicate still
    /// decides when the loop ends.
    Never,
}

/// How long to sleep between retry attempts.
#[derive(Debug, Clone, PartialEq)]
pub enum Wait {
    /// Do not sleep.
    None,
    /// Sleep the same duration before every retry.
    Fixed(Duration),
    /// Start at `initial`, multiply the previous value by `multiplier`, and
    /// never exceed `max`.
    Exponential {
        /// Wait used when `previous` is zero (capped at `max`).
        initial: Duration,
        /// Factor applied to `previous` on later retries.
        multiplier: f64,
        /// Upper bound for every wait.
        max: Duration,
    },
}

/// Stop and wait policy for [`retry`] and [`retry_with_sleep`].
///
/// The default is `Stop::Never` with `Wait::None`: every call is retried as
/// long as the predicate allows it, with no sleeping.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryConfig {
    stop: Stop,
    wait: Wait,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl RetryConfig {
    /// Create a configuration with `Stop::Never` and `Wait::None`.
    pub fn new() -> RetryConfig {
        RetryConfig {
            stop: Stop::Never,
            wait: Wait::None,
        }
    }

    /// Set the stop policy.
    pub fn stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// Set the wait policy.
    pub fn wait(mut self, wait: Wait) -> Self {
        self.wait = wait;
        self
    }

    /// The configured stop policy.
    pub fn stop_policy(&self) -> &Stop {
        &self.stop
    }

    /// The configured wait policy.
    pub fn wait_policy(&self) -> &Wait {
        &self.wait
    }
}

/// The last error and the number of attempts made, returned when retrying
/// stops without success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptError<E> {
    /// Error returned by the final attempt.
    pub error: E,
    /// Number of attempts made, starting at 1.
    pub attempts: u32,
}

/// Result of a retry loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryOutcome<T, E> {
    /// An attempt returned a value that the predicate did not want to retry.
    Success {
        /// Value returned by the successful attempt.
        value: T,
        /// Number of attempts made, including the successful one.
        attempts: u32,
    },
    /// The loop stopped on an error.
    Failure(AttemptError<E>),
}

impl<T, E> RetryOutcome<T, E> {
    /// `true` for [`RetryOutcome::Success`].
    pub fn is_success(&self) -> bool {
        matches!(self, RetryOutcome::Success { .. })
    }

    /// Number of attempts made.
    pub fn attempts(&self) -> u32 {
        match self {
            RetryOutcome::Success { attempts, .. } => *attempts,
            RetryOutcome::Failure(failure) => failure.attempts,
        }
    }

    /// Convert into a plain `Result`, dropping the attempt count.
    pub fn into_result(self) -> Result<T, E> {
        match self {
            RetryOutcome::Success { value, .. } => Ok(value),
            RetryOutcome::Failure(failure) => Err(failure.error),
        }
    }
}

/// Compute the next wait duration.
///
/// - `Wait::None` returns zero.
/// - `Wait::Fixed(d)` returns `d`.
/// - `Wait::Exponential { initial, multiplier, max }` returns
///   `initial.min(max)` when `previous` is zero, otherwise
///   `min(max, previous * multiplier)`.
///
/// `attempt` is accepted for forward compatibility and does not change the
/// result. Non-finite, zero or negative multipliers are handled without
/// panicking: `NaN` and positive infinity return `max`, zero and negative
/// values return zero, and arithmetic overflow returns `max`.
pub fn wait_duration(wait: &Wait, attempt: u32, previous: Duration) -> Duration {
    let _ = attempt;
    match wait {
        Wait::None => Duration::ZERO,
        Wait::Fixed(duration) => *duration,
        Wait::Exponential {
            initial,
            multiplier,
            max,
        } => {
            let max = *max;
            if previous.is_zero() {
                return (*initial).min(max);
            }
            let multiplier = *multiplier;
            if multiplier.is_nan() {
                return max;
            }
            if multiplier <= 0.0 {
                return Duration::ZERO;
            }
            if multiplier.is_infinite() {
                return max;
            }
            let seconds = previous.as_secs_f64() * multiplier;
            if !seconds.is_finite() {
                return max;
            }
            match Duration::try_from_secs_f64(seconds) {
                Ok(duration) => duration.min(max),
                Err(_) => max,
            }
        }
    }
}

/// Retry `action` according to `config`, using `std::thread::sleep` for waits.
///
/// `action` receives the 1-based attempt number. `is_retryable` receives the
/// result of the attempt and decides whether the loop may try again. See the
/// crate docs for the full rules.
pub fn retry<T, E, F, P>(config: &RetryConfig, action: F, is_retryable: P) -> RetryOutcome<T, E>
where
    F: FnMut(u32) -> Result<T, E>,
    P: Fn(&Result<T, E>) -> bool,
{
    retry_with_sleep(config, action, is_retryable, std::thread::sleep)
}

/// Retry `action` according to `config`, passing every planned wait to
/// `sleep` instead of sleeping.
///
/// This is the testable core of [`retry`]. The sleep closure is called after
/// each retryable result that does not hit a stop condition, including when
/// its wait is zero. It is never called on the final attempt.
pub fn retry_with_sleep<T, E, F, P, S>(
    config: &RetryConfig,
    mut action: F,
    is_retryable: P,
    mut sleep: S,
) -> RetryOutcome<T, E>
where
    F: FnMut(u32) -> Result<T, E>,
    P: Fn(&Result<T, E>) -> bool,
    S: FnMut(Duration),
{
    let mut attempt: u32 = 1;
    let mut planned = Duration::ZERO;
    let mut last_wait = Duration::ZERO;

    loop {
        let result = action(attempt);

        if !is_retryable(&result) {
            return finish(result, attempt);
        }

        let should_stop = match &config.stop {
            Stop::AfterAttempts(max_attempts) => attempt >= *max_attempts,
            Stop::AfterDelay(limit) => planned >= *limit,
            Stop::Never => false,
        };
        if should_stop || attempt == u32::MAX {
            return finish(result, attempt);
        }

        let wait = wait_duration(&config.wait, attempt, last_wait);
        planned = planned.saturating_add(wait);
        last_wait = wait;
        sleep(wait);
        attempt += 1;
    }
}

fn finish<T, E>(result: Result<T, E>, attempt: u32) -> RetryOutcome<T, E> {
    match result {
        Ok(value) => RetryOutcome::Success {
            value,
            attempts: attempt,
        },
        Err(error) => RetryOutcome::Failure(AttemptError {
            error,
            attempts: attempt,
        }),
    }
}
