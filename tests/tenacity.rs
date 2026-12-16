use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tenacity::{
    retry, retry_with_sleep, wait_duration, AttemptError, RetryConfig, RetryOutcome, Stop, Wait,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn retry_errors<T: Clone, E>(_r: &Result<T, E>) -> bool {
    _r.is_err()
}

#[test]
fn first_try_success_never_sleeps() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(5))
        .wait(Wait::Fixed(ms(100)));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let calls_ref = Rc::clone(&calls);
    let sleeps_ref = Rc::clone(&sleeps);

    let outcome: RetryOutcome<&str, &str> = retry_with_sleep(
        &config,
        |attempt| {
            calls_ref.borrow_mut().push(attempt);
            Ok("done")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );

    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: "done",
            attempts: 1
        }
    );
    assert!(outcome.is_success());
    assert_eq!(outcome.attempts(), 1);
    assert_eq!(*calls.borrow(), vec![1]);
    assert!(sleeps.borrow().is_empty());
}

#[test]
fn retries_until_success_with_fixed_wait() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(10))
        .wait(Wait::Fixed(ms(250)));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let calls_ref = Rc::clone(&calls);
    let sleeps_ref = Rc::clone(&sleeps);

    let outcome: RetryOutcome<u32, &str> = retry_with_sleep(
        &config,
        |attempt| {
            calls_ref.borrow_mut().push(attempt);
            if attempt < 4 {
                Err("not yet")
            } else {
                Ok(attempt * 10)
            }
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );

    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: 40,
            attempts: 4
        }
    );
    assert_eq!(*calls.borrow(), vec![1, 2, 3, 4]);
    assert_eq!(*sleeps.borrow(), vec![ms(250), ms(250), ms(250)]);
}

#[test]
fn non_retryable_error_stops_at_once() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(5))
        .wait(Wait::Fixed(ms(100)));
    let mut calls = 0;
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);

    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("fatal")
        },
        |result| matches!(result, Err(message) if *message == "temporary"),
        |wait| sleeps_ref.borrow_mut().push(wait),
    );

    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "fatal",
            attempts: 1
        })
    );
    assert_eq!(calls, 1);
    assert!(sleeps.borrow().is_empty());
}

#[test]
fn non_retryable_success_is_returned_when_predicate_rejects_it() {
    let config = RetryConfig::new().stop(Stop::AfterAttempts(5));
    let mut calls = 0;
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);

    let outcome: RetryOutcome<u32, &str> = retry_with_sleep(
        &config,
        |attempt| {
            calls += 1;
            Ok(attempt)
        },
        |result| matches!(result, Ok(1)),
        |wait| sleeps_ref.borrow_mut().push(wait),
    );

    // Attempt 1 returns Ok(1), which the predicate wants to retry; attempt 2
    // returns Ok(2), which is final.
    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: 2,
            attempts: 2
        }
    );
    assert_eq!(calls, 2);
    assert_eq!(*sleeps.borrow(), vec![Duration::ZERO]);
}

#[test]
fn retry_on_ok_predicate_style() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(6))
        .wait(Wait::Fixed(ms(5)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);

    let outcome: RetryOutcome<&str, &str> = retry_with_sleep(
        &config,
        |attempt| {
            if attempt < 3 {
                Ok("too small")
            } else {
                Ok("big enough")
            }
        },
        |result| matches!(result, Ok(value) if *value == "too small"),
        |wait| sleeps_ref.borrow_mut().push(wait),
    );

    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: "big enough",
            attempts: 3
        }
    );
    assert_eq!(*sleeps.borrow(), vec![ms(5), ms(5)]);
}

#[test]
fn stop_after_attempts_limits_calls_and_sleeps() {
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let mut calls = 0;

    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(1))
        .wait(Wait::Fixed(ms(50)));
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("no")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "no",
            attempts: 1
        })
    );
    assert_eq!(calls, 1);
    assert!(sleeps.borrow().is_empty());

    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let mut calls = 0;
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(3))
        .wait(Wait::Fixed(ms(50)));
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("no")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "no",
            attempts: 3
        })
    );
    assert_eq!(outcome.attempts(), 3);
    assert!(!outcome.is_success());
    assert_eq!(calls, 3);
    assert_eq!(*sleeps.borrow(), vec![ms(50), ms(50)]);
}

#[test]
fn stop_after_zero_attempts_allows_one_attempt() {
    let config = RetryConfig::new().stop(Stop::AfterAttempts(0));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let mut calls = 0;
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("no")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(calls, 1);
    assert_eq!(outcome.attempts(), 1);
    assert!(sleeps.borrow().is_empty());
}

#[test]
fn stop_after_delay_uses_total_planned_wait() {
    // limit 250ms, fixed 100ms waits: planned total before each attempt is
    // 0, 100, 200 (all < 250) then 300 (>= 250), so 4 attempts and 3 sleeps.
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(ms(250)))
        .wait(Wait::Fixed(ms(100)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let mut calls = 0;
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("busy")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(calls, 4);
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "busy",
            attempts: 4
        })
    );
    assert_eq!(*sleeps.borrow(), vec![ms(100), ms(100), ms(100)]);
}

#[test]
fn stop_after_delay_boundaries() {
    // Limit exactly equal to the first wait: one sleep is taken, then the
    // loop stops on attempt 2.
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(ms(100)))
        .wait(Wait::Fixed(ms(100)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| Err("x"),
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(outcome.attempts(), 2);
    assert_eq!(*sleeps.borrow(), vec![ms(100)]);

    // Limit zero stops before sleeping at all.
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(Duration::ZERO))
        .wait(Wait::Fixed(ms(100)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| Err("x"),
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(outcome.attempts(), 1);
    assert!(sleeps.borrow().is_empty());

    // A successful attempt inside the delay budget returns success with its
    // attempt count.
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(ms(250)))
        .wait(Wait::Fixed(ms(100)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<u32, &str> = retry_with_sleep(
        &config,
        |attempt| if attempt == 3 { Ok(7) } else { Err("x") },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: 7,
            attempts: 3
        }
    );
    assert_eq!(*sleeps.borrow(), vec![ms(100), ms(100)]);
}

#[test]
fn exponential_waits_follow_previous_cap_and_multiplier() {
    // Inside the loop `previous` is the previous wait (zero on the first
    // retry):
    // retry 1: previous 0    -> initial 100ms
    // retry 2: previous 100  -> 200ms
    // retry 3: previous 200  -> 400ms
    // retry 4: previous 400  -> 800ms
    // retry 5: previous 800  -> 1600 -> cap 1s
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(6))
        .wait(Wait::Exponential {
            initial: ms(100),
            multiplier: 2.0,
            max: Duration::from_secs(1),
        });
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| Err("again"),
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(outcome.attempts(), 6);
    assert_eq!(
        *sleeps.borrow(),
        vec![ms(100), ms(200), ms(400), ms(800), ms(1000)]
    );
}

#[test]
fn exponential_with_stop_after_delay() {
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(ms(500)))
        .wait(Wait::Exponential {
            initial: ms(100),
            multiplier: 2.0,
            max: Duration::from_secs(1),
        });
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| Err("again"),
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    // planned 0 -> sleep 100 (total 100); previous wait 100 -> sleep 200
    // (total 300); previous wait 200 -> sleep 400 (total 700); 700 >= 500
    // stops.
    assert_eq!(outcome.attempts(), 4);
    assert_eq!(*sleeps.borrow(), vec![ms(100), ms(200), ms(400)]);
}

#[test]
fn wait_duration_table() {
    // None always returns zero, regardless of attempt and previous.
    assert_eq!(
        wait_duration(&Wait::None, 1, Duration::ZERO),
        Duration::ZERO
    );
    assert_eq!(wait_duration(&Wait::None, 9, ms(500)), Duration::ZERO);

    // Fixed ignores attempt and previous.
    let fixed = Wait::Fixed(ms(75));
    assert_eq!(wait_duration(&fixed, 1, Duration::ZERO), ms(75));
    assert_eq!(wait_duration(&fixed, 4, ms(500)), ms(75));

    // Exponential: initial on previous == 0, capped by max.
    let exp = Wait::Exponential {
        initial: ms(100),
        multiplier: 3.0,
        max: ms(800),
    };
    assert_eq!(wait_duration(&exp, 1, Duration::ZERO), ms(100));
    assert_eq!(wait_duration(&exp, 2, ms(100)), ms(300));
    assert_eq!(wait_duration(&exp, 3, ms(300)), ms(800));
    assert_eq!(wait_duration(&exp, 4, ms(900)), ms(800));

    // Initial larger than max is capped immediately.
    let capped_initial = Wait::Exponential {
        initial: ms(2000),
        multiplier: 2.0,
        max: ms(500),
    };
    assert_eq!(wait_duration(&capped_initial, 1, Duration::ZERO), ms(500));

    // Multiplier below one shrinks the wait.
    let shrinking = Wait::Exponential {
        initial: ms(400),
        multiplier: 0.5,
        max: Duration::from_secs(10),
    };
    assert_eq!(wait_duration(&shrinking, 1, Duration::ZERO), ms(400));
    assert_eq!(wait_duration(&shrinking, 2, ms(400)), ms(200));
    assert_eq!(wait_duration(&shrinking, 3, ms(200)), ms(100));
}

#[test]
fn exponential_handles_odd_multipliers_without_panicking() {
    let base = |multiplier: f64| Wait::Exponential {
        initial: ms(100),
        multiplier,
        max: ms(1000),
    };
    // Zero and negative multipliers return zero after the first wait.
    assert_eq!(wait_duration(&base(0.0), 2, ms(100)), Duration::ZERO);
    assert_eq!(wait_duration(&base(-2.0), 2, ms(100)), Duration::ZERO);
    // NaN returns max; positive infinity returns max.
    assert_eq!(wait_duration(&base(f64::NAN), 2, ms(100)), ms(1000));
    assert_eq!(wait_duration(&base(f64::INFINITY), 2, ms(100)), ms(1000));
    // Huge values overflow and are clamped to max.
    assert_eq!(wait_duration(&base(1e300), 2, ms(100)), ms(1000));
    // Subnormal tiny multipliers yield a tiny or zero wait, never a panic.
    let tiny = wait_duration(&base(1e-300), 2, ms(100));
    assert!(tiny <= ms(1));
}

#[test]
fn never_sleeps_on_final_failure() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(2))
        .wait(Wait::Fixed(ms(40)));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), u32> =
        retry_with_sleep(&config, Err, std::result::Result::is_err, |wait| {
            sleeps_ref.borrow_mut().push(wait)
        });
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: 2,
            attempts: 2
        })
    );
    // One sleep between attempts 1 and 2; none after the final failure.
    assert_eq!(*sleeps.borrow(), vec![ms(40)]);
}

#[test]
fn failure_into_result_returns_last_error() {
    let outcome: RetryOutcome<u32, &str> = RetryOutcome::Failure(AttemptError {
        error: "boom",
        attempts: 3,
    });
    assert_eq!(outcome.into_result(), Err("boom"));
    let success: RetryOutcome<u32, &str> = RetryOutcome::Success {
        value: 9,
        attempts: 2,
    };
    assert_eq!(success.into_result(), Ok(9));
}

#[test]
fn retry_config_defaults_and_accessors() {
    let config = RetryConfig::default();
    assert_eq!(*config.stop_policy(), Stop::Never);
    assert_eq!(*config.wait_policy(), Wait::None);
    assert_eq!(config, RetryConfig::new());

    let config = config
        .stop(Stop::AfterAttempts(3))
        .wait(Wait::Fixed(ms(10)));
    assert_eq!(*config.stop_policy(), Stop::AfterAttempts(3));
    assert_eq!(*config.wait_policy(), Wait::Fixed(ms(10)));

    // RetryOutcome helpers on both variants.
    let ok: RetryOutcome<u8, u8> = RetryOutcome::Success {
        value: 1,
        attempts: 2,
    };
    assert!(ok.is_success());
    assert_eq!(ok.attempts(), 2);
    let err: RetryOutcome<u8, u8> = RetryOutcome::Failure(AttemptError {
        error: 5,
        attempts: 4,
    });
    assert!(!err.is_success());
    assert_eq!(err.attempts(), 4);
}

#[test]
fn retry_uses_real_sleep_and_shared_counter() {
    let calls = Arc::new(AtomicU32::new(0));
    let calls_ref = Arc::clone(&calls);
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(3))
        .wait(Wait::Fixed(ms(1)));
    let outcome: RetryOutcome<u32, &str> = retry(
        &config,
        |attempt| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            if attempt == 2 {
                Ok(attempt)
            } else {
                Err("retry me")
            }
        },
        std::result::Result::is_err,
    );
    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: 2,
            attempts: 2
        }
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn retry_real_sleep_stops_after_attempts() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(2))
        .wait(Wait::None);
    let attempts = Arc::new(AtomicU32::new(0));
    let attempts_ref = Arc::clone(&attempts);
    let outcome: RetryOutcome<(), &str> = retry(
        &config,
        |_| {
            attempts_ref.fetch_add(1, Ordering::SeqCst);
            Err("still failing")
        },
        std::result::Result::is_err,
    );
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "still failing",
            attempts: 2
        })
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[test]
fn after_delay_saturates_at_duration_max_without_panicking() {
    let config = RetryConfig::new()
        .stop(Stop::AfterDelay(Duration::MAX))
        .wait(Wait::Fixed(Duration::MAX));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let mut calls = 0;
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| {
            calls += 1;
            Err("busy")
        },
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(calls, 2);
    assert_eq!(
        outcome,
        RetryOutcome::Failure(AttemptError {
            error: "busy",
            attempts: 2
        })
    );
    assert_eq!(*sleeps.borrow(), vec![Duration::MAX]);
}

#[test]
fn zero_initial_exponential_stays_zero_inside_retry_loop() {
    let config = RetryConfig::new()
        .stop(Stop::AfterAttempts(4))
        .wait(Wait::Exponential {
            initial: Duration::ZERO,
            multiplier: 2.0,
            max: ms(100),
        });
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<(), &str> = retry_with_sleep(
        &config,
        |_| Err("x"),
        std::result::Result::is_err,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(outcome.attempts(), 4);
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::ZERO, Duration::ZERO, Duration::ZERO]
    );
}

#[test]
fn retry_errors_helper_is_unused_but_type_checks() {
    // Keep a plain function pointer predicate around to prove the signature
    // accepts ordinary functions as well as closures.
    let config = RetryConfig::new().stop(Stop::AfterAttempts(3));
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let sleeps_ref = Rc::clone(&sleeps);
    let outcome: RetryOutcome<u8, &str> = retry_with_sleep(
        &config,
        |attempt| if attempt == 3 { Ok(9) } else { Err("x") },
        retry_errors,
        |wait| sleeps_ref.borrow_mut().push(wait),
    );
    assert_eq!(
        outcome,
        RetryOutcome::Success {
            value: 9,
            attempts: 3
        }
    );
    assert_eq!(*sleeps.borrow(), vec![Duration::ZERO, Duration::ZERO]);
}
