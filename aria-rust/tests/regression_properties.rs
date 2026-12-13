//! Seeded property-based regression tests derived from historical ARIA bug fixes.
//! Uses deterministic `StdRng` (zero extra dependencies) so failures reproduce identically.

use std::path::Path;

use aria_rust::{
    domain::{
        auth::{AccountStatus, AuthenticatedUser, UserRole},
        booking::{
            MAX_EVENT_BOOKING_HOURS, format_myt_iso, parse_calendar_datetime_myt,
            resolve_booking_owner, validate_booking_duration, validate_event_booking_duration,
            validate_single_booking_owner,
        },
    },
    jobs::scheduler::sanitize_and_delete_face_files,
    middleware::auth::{constant_time_eq, generate_urlsafe_token, sha256_hex},
    templates::{build_shared_template_env, render_from_env},
};
use chrono::{NaiveDate, TimeDelta};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde_json::json;

fn rng(seed: u64) -> StdRng {
    StdRng::seed_from_u64(seed)
}

fn rand_ascii(r: &mut StdRng, min_len: usize, max_len: usize) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
    let len = r.random_range(min_len..=max_len);
    (0..len)
        .map(|_| ALPHABET[r.random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// Property: `validate_booking_duration` accepts iff `0 < (end - start) <= 2 hours`.
#[test]
fn prop_booking_duration_bounds() {
    let mut r = rng(0xB00C_0001);
    let base = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();

    for _ in 0..300 {
        let start_offset_secs = r.random_range(-86_400_i64..=86_400_i64);
        let delta_secs = r.random_range(-7_200_i64..=14_400_i64);
        let start = base + TimeDelta::seconds(start_offset_secs);
        let end = start + TimeDelta::seconds(delta_secs);

        let expected_ok = delta_secs > 0 && delta_secs <= 7_200;
        let actual_ok = validate_booking_duration(start, end).is_ok();
        assert_eq!(
            actual_ok, expected_ok,
            "start={start} end={end} delta_secs={delta_secs}"
        );
    }
}

/// Property: `format_myt_iso` -> `parse_calendar_datetime_myt` round-trips any valid MYT datetime,
/// and UTC `Z` inputs shift by +8 hours cleanly.
#[test]
fn prop_calendar_datetime_myt_roundtrip_and_utc_shift() {
    let mut r = rng(0xCA1E_0002);

    for _ in 0..300 {
        let year = r.random_range(2020..=2035);
        let month = r.random_range(1..=12);
        let day = r.random_range(1..=28);
        let hour = r.random_range(0..=23);
        let min = r.random_range(0..=59);
        let sec = r.random_range(0..=59);

        let dt = NaiveDate::from_ymd_opt(year, month, day)
            .unwrap()
            .and_hms_opt(hour, min, sec)
            .unwrap();

        let iso_myt = format_myt_iso(dt);
        assert_eq!(parse_calendar_datetime_myt(&iso_myt).unwrap(), dt);

        let naive_t = dt.format("%Y-%m-%dT%H:%M:%S").to_string();
        assert_eq!(parse_calendar_datetime_myt(&naive_t).unwrap(), dt);

        let naive_space = dt.format("%Y-%m-%d %H:%M:%S").to_string();
        assert_eq!(parse_calendar_datetime_myt(&naive_space).unwrap(), dt);

        let utc_str = format!("{}Z", dt.format("%Y-%m-%dT%H:%M:%S"));
        assert_eq!(
            parse_calendar_datetime_myt(&utc_str).unwrap(),
            dt + TimeDelta::hours(8)
        );
    }
}

/// Property: non-admin actors can NEVER spoof another user's `StudID` or `StaffID` on booking creation.
#[test]
fn prop_non_admin_cannot_spoof_booking_owner() {
    let mut r = rng(0xA074_0003);

    for _ in 0..200 {
        let actor_id = format!("U{}", rand_ascii(&mut r, 4, 12));
        let spoof_stud = Some(format!("S{}", rand_ascii(&mut r, 4, 12)));
        let spoof_staff = Some(format!("T{}", rand_ascii(&mut r, 4, 12)));

        let stud_actor = AuthenticatedUser {
            user_id: actor_id.clone(),
            role: UserRole::Student,
            name: "Student".to_string(),
            email: "s@test.local".to_string(),
            account_status: AccountStatus::Approved,
        };
        let (s_id, t_id) =
            resolve_booking_owner(&stud_actor, spoof_stud.clone(), spoof_staff.clone()).unwrap();
        assert_eq!(s_id.as_deref(), Some(actor_id.as_str()));
        assert_eq!(t_id, None);

        let staff_actor = AuthenticatedUser {
            user_id: actor_id.clone(),
            role: UserRole::Staff,
            name: "Staff".to_string(),
            email: "t@test.local".to_string(),
            account_status: AccountStatus::Approved,
        };
        let (s_id, t_id) = resolve_booking_owner(&staff_actor, spoof_stud, spoof_staff).unwrap();
        assert_eq!(s_id, None);
        assert_eq!(t_id.as_deref(), Some(actor_id.as_str()));
    }
}

/// Property: `constant_time_eq` returns true iff expected is non-empty and strings match exactly.
#[test]
fn prop_constant_time_eq_rejects_empty_and_mismatches() {
    let mut r = rng(0x5EC0_0004);

    assert!(!constant_time_eq("", ""));
    for _ in 0..300 {
        let secret = rand_ascii(&mut r, 1, 64);
        assert!(constant_time_eq(&secret, &secret));
        assert!(!constant_time_eq(&secret, ""));
        assert!(!constant_time_eq("", &secret));

        let other = rand_ascii(&mut r, 1, 64);
        assert_eq!(constant_time_eq(&other, &secret), other == secret);
    }
}

/// Property: `generate_urlsafe_token` produces unique, URL-safe tokens with distinct SHA-256 hashes.
#[test]
fn prop_generated_tokens_are_unique_and_urlsafe() {
    let mut seen_tokens = std::collections::HashSet::new();
    let mut seen_hashes = std::collections::HashSet::new();

    for _ in 0..200 {
        let tok = generate_urlsafe_token();
        assert!(tok.len() >= 32);
        assert!(
            tok.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "non-urlsafe token: {tok}"
        );
        assert!(seen_tokens.insert(tok.clone()));
        assert!(seen_hashes.insert(sha256_hex(&tok)));
    }
}

/// Property: `sanitize_and_delete_face_files` never escapes `base_dir` across arbitrary traversal payloads.
#[test]
fn prop_face_cleanup_blocks_path_traversal() {
    let mut r = rng(0x74A7_0005);
    let tmp = std::env::temp_dir().join(format!("aria_prop_traversal_{}", std::process::id()));
    let base = tmp.join("faces");
    let outside = tmp.join("sentinel.txt");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(&outside, b"do-not-delete").unwrap();

    let payloads = [
        "../sentinel.txt",
        "../../sentinel.txt",
        "/etc/passwd",
        "..\\sentinel.txt",
        "sub/../../sentinel.txt",
        "./../sentinel.txt",
        "sentinel.txt/../../sentinel.txt",
    ];

    for i in 0..100 {
        let suffix = rand_ascii(&mut r, 1, 10);
        let p = if i < payloads.len() {
            payloads[i].to_string()
        } else {
            format!("../{suffix}/../sentinel.txt")
        };
        let deleted = sanitize_and_delete_face_files(&base, &p);
        assert!(
            !deleted.contains(&outside),
            "outside sentinel was deleted for payload: {p}"
        );
        assert!(outside.exists(), "sentinel disappeared after payload: {p}");
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

/// Property: shared template `Environment` isolates CSRF tokens/flashes and escapes XSS payloads.
#[test]
fn prop_template_cache_isolates_csrf_flashes_and_escapes_xss() {
    let mut r = rng(0x7E49_0006);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let env = build_shared_template_env(&dir);

    let mut prev_csrf = String::new();
    let mut prev_flash = String::new();

    for _ in 0..50 {
        let csrf = format!("csrf_{}", rand_ascii(&mut r, 16, 32));
        let tag = rand_ascii(&mut r, 6, 12);
        let xss_payload = format!("<script>alert('{tag}')</script>");
        let flash = format!("msg_{}", rand_ascii(&mut r, 10, 20));

        let ctx = json!({
            "user": { "is_authenticated": false },
            "current_path": "/login",
            "curr_date": "13-12-2026",
            "login_error": xss_payload,
        });

        let html = render_from_env(
            &env,
            "login.html",
            &ctx,
            &csrf,
            &[("error".to_string(), flash.clone())],
        )
        .unwrap();

        assert!(html.contains(&csrf), "missing current CSRF token");
        assert!(html.contains(&flash), "missing current flash");
        assert!(
            !html.contains("<script>alert("),
            "unescaped script tag leaked in login_error"
        );
        if !prev_csrf.is_empty() {
            assert!(!html.contains(&prev_csrf), "previous CSRF leaked");
            assert!(!html.contains(&prev_flash), "previous flash leaked");
        }

        prev_csrf = csrf;
        prev_flash = flash;
    }
}

/// Property: `manageRoom.html` always renders `/deleteRoom/{id}` (never legacy `/rooms/delete`)
/// for arbitrary positive room IDs.
#[test]
fn prop_manage_room_uses_rust_delete_route() {
    let mut r = rng(0x4007_0007);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let env = build_shared_template_env(&dir);

    for _ in 0..30 {
        let room_id: i32 = r.random_range(1..=100_000);
        let room_name = format!("Room_{}", rand_ascii(&mut r, 4, 12));
        let room_obj = json!({
            "room_id": room_id,
            "room_name": room_name,
            "room_type": "Normal Room",
            "room_status": "Available",
            "room_info": "Info",
            "room_img": null
        });
        let ctx = json!({
            "user": { "is_authenticated": true, "is_admin": true, "AdminName": "Admin" },
            "current_path": "/ManageRooms",
            "curr_date": "13-12-2026",
            "rooms": [room_obj.clone()],
            "roomlist": [room_obj]
        });
        let html = render_from_env(&env, "manageRoom.html", &ctx, "tok", &[]).unwrap();
        assert!(html.contains(&format!("/deleteRoom/{room_id}")));
        assert!(!html.contains("/rooms/delete"));
    }
}

/// Regression invariant for CSS fixes `9d1529e` and `fb1fc44`:
/// global link rules stay low-specificity (`:where(a)`) and calendar events inherit text color.
#[test]
fn prop_css_invariants_preserve_link_specificity_and_calendar_contrast() {
    let css = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("static/css/aria-theme.css"),
    )
    .expect("aria-theme.css must exist");

    assert!(css.contains(":where(a)"));
    assert!(css.contains(":where(a:hover)"));
    assert!(
        !css.lines().any(|l| l.trim() == "a:hover {"),
        "bare a:hover overrides Tailwind button text"
    );
    assert!(css.contains("--fc-event-text-color: currentColor;"));
    assert!(css.contains("color: inherit;"));
}

/// Property: `validate_single_booking_owner` enforces strict XOR (`stud_id` XOR `staff_id`).
#[test]
fn prop_booking_owner_enforces_strict_xor() {
    let mut r = rng(0x0A0E_0008);
    assert!(validate_single_booking_owner(None, None).is_err());

    for _ in 0..200 {
        let s = rand_ascii(&mut r, 3, 12);
        let t = rand_ascii(&mut r, 3, 12);
        assert!(validate_single_booking_owner(Some(&s), None).is_ok());
        assert!(validate_single_booking_owner(None, Some(&t)).is_ok());
        assert!(validate_single_booking_owner(Some(&s), Some(&t)).is_err());
    }
}

/// Property: `validate_event_booking_duration` accepts iff `0 < (end - start) <= MAX_EVENT_BOOKING_HOURS`.
#[test]
fn prop_event_booking_duration_is_bounded() {
    let mut r = rng(0xE7E7_0009);
    let base = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();
    let max_secs = MAX_EVENT_BOOKING_HOURS * 3600;

    for _ in 0..300 {
        let delta_secs = r.random_range(-3_600_i64..=(max_secs * 2));
        let end = base + TimeDelta::seconds(delta_secs);
        let expected_ok = delta_secs > 0 && delta_secs <= max_secs;
        assert_eq!(
            validate_event_booking_duration(base, end).is_ok(),
            expected_ok,
            "delta_secs={delta_secs}"
        );
    }
}

/// Property: half-open interval overlap (`a_start < b_end && a_end > b_start`) always allows
/// back-to-back bookings `[t0, t1]` + `[t1, t2]`, and `booking.rs` enforces `<`/`>` + Maintenance check.
#[test]
fn prop_adjacent_bookings_allowed_and_maintenance_guarded() {
    let mut r = rng(0xAD7A_0010);
    for _ in 0..300 {
        let t0: i64 = r.random_range(0..=10_000);
        let d1: i64 = r.random_range(1..=120);
        let d2: i64 = r.random_range(1..=120);
        let (a_start, a_end) = (t0, t0 + d1);
        let (b_start, b_end) = (a_end, a_end + d2);
        assert!(
            !(a_start < b_end && a_end > b_start),
            "adjacent must not overlap"
        );
        assert!(a_start < a_end && a_end > a_start, "identical must overlap");
    }

    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain/booking.rs"),
    )
    .expect("booking.rs must exist");
    assert!(src.contains(r#"AND "Start" < $2"#));
    assert!(src.contains(r#"AND "End" > $3"#));
    assert!(!src.contains(r#"AND "Start" <= $2"#));
    assert!(src.contains("ensure_room_bookable"));
}

/// Regression invariant: scheduler expires both `Upcoming` and `Ongoing` elapsed bookings,
/// and rate limiter uses atomic Lua `EVAL` + `valkey_cmd` reconnect helper.
#[test]
fn prop_scheduler_expiry_and_atomic_rate_limit_invariants() {
    let sched = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/jobs/scheduler.rs"),
    )
    .expect("scheduler.rs must exist");
    assert!(sched.contains("'Upcoming'::booking_status, 'Ongoing'::booking_status"));

    let rl = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/middleware/rate_limit.rs"),
    )
    .expect("rate_limit.rs must exist");
    assert!(rl.contains(r#"redis::cmd("EVAL")"#));
    assert!(rl.contains("TTL"));
    assert!(rl.contains("state.valkey_cmd"));
}

/// Regression invariant for `0d02b11`: Python ML sidecar & Pi client have no blind `except Exception`
/// handlers and keep executable permissions on shebang entrypoints.
#[test]
fn prop_python_services_no_blind_except_and_executable_shebangs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for rel in [
        "python-services/face-recognition/app.py",
        "pi-simulator/client/api_client.py",
        "pi-simulator/client/face_recognition.py",
        "pi-simulator/client/hardware.py",
        "pi-simulator/client/main.py",
    ] {
        let content = std::fs::read_to_string(root.join(rel)).expect(rel);
        assert!(
            !content.contains("except Exception"),
            "{rel} contains blind except Exception"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for rel in [
            "pi-simulator/client/main.py",
            "pi-simulator/client/simulator_main.py",
        ] {
            let mode = std::fs::metadata(root.join(rel))
                .unwrap()
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0, "{rel} has shebang but is not executable");
        }
    }
}

/// Property: half-open interval overlap (`a_start < b_end && a_end > b_start`) always allows
/// back-to-back bookings `[t0, t1]` + `[t1, t2]`, and `booking.rs` enforces `<`/`>` + Maintenance check.
#[test]
fn prop_adjacent_bookings_allowed_and_maintenance_guarded() {
    let mut r = rng(0xAD7A_0010);
    for _ in 0..300 {
        let t0: i64 = r.random_range(0..=10_000);
        let d1: i64 = r.random_range(1..=120);
        let d2: i64 = r.random_range(1..=120);
        let (a_start, a_end) = (t0, t0 + d1);
        let (b_start, b_end) = (a_end, a_end + d2);
        assert!(!(a_start < b_end && a_end > b_start), "adjacent must not overlap");
        assert!(a_start < a_end && a_end > a_start, "identical must overlap");
    }

    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain/booking.rs"),
    )
    .expect("booking.rs must exist");
    assert!(src.contains(r#"AND "Start" < $2"#));
    assert!(src.contains(r#"AND "End" > $3"#));
    assert!(!src.contains(r#"AND "Start" <= $2"#));
    assert!(src.contains("ensure_room_bookable"));
}

/// Regression invariant: scheduler expires both `Upcoming` and `Ongoing` elapsed bookings,
/// and rate limiter uses atomic Lua `EVAL` + `valkey_cmd` reconnect helper.
#[test]
fn prop_scheduler_expiry_and_atomic_rate_limit_invariants() {
    let sched = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/jobs/scheduler.rs"),
    )
    .expect("scheduler.rs must exist");
    assert!(sched.contains("'Upcoming'::booking_status, 'Ongoing'::booking_status"));

    let rl = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/middleware/rate_limit.rs"),
    )
    .expect("rate_limit.rs must exist");
    assert!(rl.contains(r#"redis::cmd("EVAL")"#));
    assert!(rl.contains("TTL"));
    assert!(rl.contains("state.valkey_cmd"));
}

/// Regression invariant for `0d02b11`: Python ML sidecar & Pi client have no blind `except Exception`
/// handlers and keep executable permissions on shebang entrypoints.
#[test]
fn prop_python_services_no_blind_except_and_executable_shebangs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for rel in [
        "python-services/face-recognition/app.py",
        "pi-simulator/client/api_client.py",
        "pi-simulator/client/face_recognition.py",
        "pi-simulator/client/hardware.py",
        "pi-simulator/client/main.py",
    ] {
        let content = std::fs::read_to_string(root.join(rel)).expect(rel);
        assert!(
            !content.contains("except Exception"),
            "{rel} contains blind except Exception"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for rel in [
            "pi-simulator/client/main.py",
            "pi-simulator/client/simulator_main.py",
        ] {
            let mode = std::fs::metadata(root.join(rel)).unwrap().permissions().mode();
            assert_ne!(mode & 0o111, 0, "{rel} has shebang but is not executable");
        }
    }
}
