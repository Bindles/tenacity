# tenacity

[![CI](https://github.com/Bindles/tenacity/actions/workflows/ci.yml/badge.svg)](https://github.com/Bindles/tenacity/actions/workflows/ci.yml)

Retry loops with stop and wait policies shaped like Python's `tenacity`,
with an injectable sleeper so tests stay fast and deterministic.

**Ports:** tenacity (PyPI: `tenacity`)

Part of [#rustports](https://github.com/Bindles/bindles#rust-ports-rustports).

Online: [GitHub][port-repo] · [Docs][port-docs] ·
[How and why][port-blog] · [Map][port-map].

[port-repo]: https://github.com/Bindles/tenacity
[port-docs]: https://bindles-rust-ports-7k5h3q.freebuff.site/docs/tenacity
[port-blog]: https://bindles-rust-ports-7k5h3q.freebuff.site/blog/tenacity-how-and-why
[port-map]: https://github.com/Bindles/bindles#rust-ports-rustports

## Install

Not on crates.io yet. Use a git dependency:

```toml
[dependencies]
tenacity = { git = "https://github.com/Bindles/tenacity" }
```

Dependencies: none.

## Quick start

```rust
use std::time::Duration;
use tenacity::{retry_with_sleep, RetryConfig, RetryOutcome, Stop, Wait};

fn main() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(4))
        .wait(Wait::Fixed(Duration::from_millis(50)));

    let mut sleeps = Vec::new();
    let outcome = retry_with_sleep(
        &config,
        |attempt| if attempt < 3 { Err("temporary") } else { Ok("done") },
        |result| result.is_err(),
        |wait| sleeps.push(wait),
    );

    assert_eq!(outcome, RetryOutcome::Success { value: "done", attempts: 3 });
    assert_eq!(sleeps, vec![Duration::from_millis(50), Duration::from_millis(50)]);
}
```

## API

| Item | Description |
|---|---|
| `Stop::AfterAttempts(u32)` | Stop once this many attempts have been made (`0` and `1` both mean one attempt). |
| `Stop::AfterDelay(Duration)` | Stop once the total planned wait is at least this long. |
| `Stop::Never` | Never stop because of the stop policy. |
| `Wait::None` | Sleep zero between retries. |
| `Wait::Fixed(Duration)` | Sleep the same duration before every retry. |
| `Wait::Exponential { initial, multiplier, max }` | First wait is `initial.min(max)`; later waits multiply the previous value by `multiplier`, capped at `max`. |
| `RetryConfig::new()` | `Stop::Never` + `Wait::None` (`Default` is the same). |
| `.stop(Stop)` / `.wait(Wait)` | Builder setters. |
| `.stop_policy()` / `.wait_policy()` | Read the configured policies. |
| `AttemptError<E> { error, attempts }` | Final error and number of attempts made. |
| `RetryOutcome<T, E>` | `Success { value, attempts }` or `Failure(AttemptError<E>)`; helpers `is_success()`, `attempts()`, `into_result()`. |
| `retry(config, action, is_retryable)` | Retry loop using `std::thread::sleep`. |
| `retry_with_sleep(config, action, is_retryable, sleep)` | Same loop; every planned wait (including zero) goes to `sleep` instead of sleeping. |
| `wait_duration(&Wait, attempt, previous)` | Pure wait calculation. |

## Behaviour

Attempts are numbered from 1. Each iteration calls `action(attempt)` and then
`is_retryable(&result)`.

- If the predicate returns `false`, the loop stops at once and returns
  `Success { value, attempts }` for `Ok` or `Failure(AttemptError { error,
  attempts })` for `Err`, regardless of the stop policy. This supports both
  retry-on-error predicates (`|r| r.is_err()`) and retry-on-result predicates
  (for example retrying `Ok(1)` until another value appears).
- If the predicate returns `true`, the stop policy is checked:
  - `AfterAttempts(n)` stops when `attempt >= n`.
  - `AfterDelay(limit)` stops when the total planned wait so far is `>= limit`.
    The check happens before the next wait is computed, so the last retry can
    make the planned total exceed the limit.
  - `Never` does not stop.
- Otherwise the wait is computed with `wait_duration(&config.wait, attempt,
  previous_wait)` (zero before the first retry), added to the total planned
  wait, passed to the sleep closure, and the next attempt starts. The sleep
  closure is never called after the final attempt. `Stop::AfterDelay`
  compares against the total planned wait, not the single previous wait.

`wait_duration`:

| Policy | Result |
|---|---|
| `None` | zero |
| `Fixed(d)` | `d` |
| `Exponential`, `previous == 0` | `min(initial, max)` |
| `Exponential`, `previous > 0` | `min(max, previous * multiplier)` |

`attempt` is accepted for forward compatibility and does not change the
result. Inside the retry loop `previous` is the previous wait, so
`initial = 100ms`, `multiplier = 2`, `max = 1s` plans `100ms`, `200ms`,
`400ms`, `800ms`, `1s`, `1s`, … If `initial` is zero, every later wait is also
zero because each later wait multiplies the previous wait. For odd multipliers
there are no panics: `NaN` and positive infinity return `max`, zero and
negative values return zero, and arithmetic overflow returns `max`. The
planned-total sum used by `Stop::AfterDelay` uses saturating addition, so huge
waits cannot overflow or panic.

## Divergences and limits

- No random jitter, no `wait_random`, `wait_incrementing` or
  `wait_chain`-style policies; only `None`, `Fixed` and `Exponential`.
- No retry callbacks (`before`, `after`, `retry_error_callback`), statistics,
  logging, async actions or cancellation tokens.
- `AfterDelay` measures planned sleep time, not wall-clock time spent inside
  the action.
- `Stop::Never`, and `AfterDelay` with `Wait::None` and a positive limit, can
  loop forever when the predicate always returns `true`; that is the caller's
  choice, as in the Python package.
- `retry` blocks with `std::thread::sleep`. In async code use
  `retry_with_sleep` and schedule the reported waits on your runtime.
- The attempt counter stops at `u32::MAX` instead of overflowing.

## Tests

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

The suite covers first-try success, fixed waits, non-retryable errors and
results, retry-on-Ok predicates, stop after attempts (including `0` and `1`),
stop after delay boundaries and saturation at `Duration::MAX`, exponential
growth with caps, zero initial waits and odd multipliers, the `wait_duration`
table, never sleeping on the final failure, and the real-sleep `retry` wrapper
with short waits.

## License

MIT. See [LICENSE](LICENSE).
