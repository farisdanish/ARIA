use std::collections::HashMap;
use std::env;

use aria_rust::config::now_myt;
use aria_rust::domain::booking::BookingStatus;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use sqlx::PgPool;

const SEED_TAG: &str = "[SEED]";

const ROOM_PURPOSES: &[&str] = &[
    "Group Study Session",
    "Project Discussion",
    "Tutorial Review",
    "Code Pairing",
    "Research Sync",
    "Thesis Consultation",
];

const EVENT_PURPOSES: &[&str] = &[
    "Department Seminar",
    "Tech Talk Workshop",
    "Student Society AGM",
    "Guest Lecture",
    "Hackathon Briefing",
];

struct Args {
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    count: usize,
    ratio: f64,
    seed: Option<u64>,
    dry_run: bool,
    clear_seeded: bool,
    allow_prod: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        start: None,
        end: None,
        count: 30,
        ratio: 0.75,
        seed: None,
        dry_run: false,
        clear_seeded: false,
        allow_prod: false,
    };

    let mut it = env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--start" => {
                let v = it.next().ok_or("missing value for --start")?;
                args.start = Some(
                    NaiveDate::parse_from_str(&v, "%Y-%m-%d")
                        .map_err(|_| format!("invalid --start date: {v}"))?,
                );
            }
            "--end" => {
                let v = it.next().ok_or("missing value for --end")?;
                args.end = Some(
                    NaiveDate::parse_from_str(&v, "%Y-%m-%d")
                        .map_err(|_| format!("invalid --end date: {v}"))?,
                );
            }
            "--count" => {
                let v = it.next().ok_or("missing value for --count")?;
                args.count = v.parse().map_err(|_| format!("invalid --count: {v}"))?;
            }
            "--ratio" => {
                let v = it.next().ok_or("missing value for --ratio")?;
                args.ratio = v.parse().map_err(|_| format!("invalid --ratio: {v}"))?;
                if !(0.0..=1.0).contains(&args.ratio) {
                    return Err("--ratio must be between 0.0 and 1.0".to_string());
                }
            }
            "--seed" => {
                let v = it.next().ok_or("missing value for --seed")?;
                args.seed = Some(v.parse().map_err(|_| format!("invalid --seed: {v}"))?);
            }
            "--dry-run" => args.dry_run = true,
            "--clear-seeded" => args.clear_seeded = true,
            "--allow-prod" => args.allow_prod = true,
            "-h" | "--help" => {
                println!(
                    "Usage: cargo run --bin seed_bookings -- --start YYYY-MM-DD --end YYYY-MM-DD [--count 30] [--ratio 0.75] [--seed 42] [--dry-run] [--clear-seeded] [--allow-prod]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if !args.clear_seeded && (args.start.is_none() || args.end.is_none()) {
        return Err("provide --start and --end (or --clear-seeded)".to_string());
    }
    if let (Some(s), Some(e)) = (args.start, args.end)
        && e < s
    {
        return Err("--end must be >= --start".to_string());
    }
    Ok(args)
}

fn overlaps(
    a_start: NaiveDateTime,
    a_end: NaiveDateTime,
    b_start: NaiveDateTime,
    b_end: NaiveDateTime,
) -> bool {
    a_start < b_end && b_start < a_end
}

fn pick_status(
    start: NaiveDateTime,
    end: NaiveDateTime,
    now: NaiveDateTime,
    rng: &mut StdRng,
) -> BookingStatus {
    if rng.random_ratio(1, 10) {
        return BookingStatus::Cancelled;
    }
    if end <= now {
        BookingStatus::Completed
    } else if start <= now && now < end {
        BookingStatus::Ongoing
    } else {
        BookingStatus::Upcoming
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    let args = parse_args().map_err(|e| {
        eprintln!("Error: {e}");
        e
    })?;

    let app_env = env::var("APP_ENV").unwrap_or_default().to_lowercase();
    if app_env == "production" && !args.allow_prod {
        return Err("Refusing to run with APP_ENV=production without --allow-prod".into());
    }

    let database_url =
        env::var("DATABASE_URL").map_err(|_| "DATABASE_URL environment variable is required")?;
    let pool = PgPool::connect(&database_url).await?;
    let mut tx = pool.begin().await?;

    let mut deleted_rooms = 0u64;
    let mut deleted_events = 0u64;
    if args.clear_seeded {
        let pattern = format!("{SEED_TAG}%");
        if args.dry_run {
            let rc: i64 =
                sqlx::query_scalar(r#"SELECT COUNT(*) FROM roombookings WHERE "Purpose" LIKE $1"#)
                    .bind(&pattern)
                    .fetch_one(&mut *tx)
                    .await?;
            let ec: i64 =
                sqlx::query_scalar(r#"SELECT COUNT(*) FROM eventbookings WHERE "Purpose" LIKE $1"#)
                    .bind(&pattern)
                    .fetch_one(&mut *tx)
                    .await?;
            println!("[dry-run] would delete {rc} roombookings and {ec} eventbookings seeded rows");
        } else {
            deleted_rooms = sqlx::query(r#"DELETE FROM roombookings WHERE "Purpose" LIKE $1"#)
                .bind(&pattern)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            deleted_events = sqlx::query(r#"DELETE FROM eventbookings WHERE "Purpose" LIKE $1"#)
                .bind(&pattern)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        }
    }

    let (Some(start_date), Some(end_date)) = (args.start, args.end) else {
        if !args.dry_run {
            tx.commit().await?;
        }
        println!(
            "Cleared seeded rows: roombookings={deleted_rooms}, eventbookings={deleted_events}"
        );
        return Ok(());
    };

    let students: Vec<String> = sqlx::query_scalar(
        r#"SELECT "StudID" FROM student WHERE "AccountStatus" = 'Approved' ORDER BY "StudID""#,
    )
    .fetch_all(&mut *tx)
    .await?;
    let staff: Vec<String> = sqlx::query_scalar(
        r#"SELECT "StaffID" FROM staff WHERE "AccountStatus" = 'Approved' ORDER BY "StaffID""#,
    )
    .fetch_all(&mut *tx)
    .await?;
    if students.is_empty() && staff.is_empty() {
        return Err("No approved students or staff found in database".into());
    }

    let rooms: Vec<(i32, Option<String>)> = sqlx::query_as(
        r#"SELECT "RoomID", "RoomType" FROM roomlist WHERE "RoomStatus" != 'Maintenance' ORDER BY "RoomID""#,
    )
    .fetch_all(&mut *tx)
    .await?;
    let normal_rooms: Vec<i32> = rooms
        .iter()
        .filter(|(_, t)| t.as_deref() == Some("Normal Room"))
        .map(|(id, _)| *id)
        .collect();
    let event_rooms: Vec<i32> = rooms
        .iter()
        .filter(|(_, t)| t.as_deref() != Some("Normal Room"))
        .map(|(id, _)| *id)
        .collect();
    if normal_rooms.is_empty() && event_rooms.is_empty() {
        return Err("No non-maintenance rooms found in database".into());
    }

    let range_start = start_date.and_time(NaiveTime::MIN);
    let range_end = (end_date + TimeDelta::days(1)).and_time(NaiveTime::MIN);

    let mut occupied: HashMap<i32, Vec<(NaiveDateTime, NaiveDateTime)>> = HashMap::new();
    let existing_r: Vec<(i32, NaiveDateTime, NaiveDateTime)> = sqlx::query_as(
        r#"SELECT "RoomID", "Start", "End" FROM roombookings WHERE "RBookStatus" != 'Cancelled' AND "Start" < $2 AND "End" > $1"#,
    )
    .bind(range_start)
    .bind(range_end)
    .fetch_all(&mut *tx)
    .await?;
    for (rid, s, e) in existing_r {
        occupied.entry(rid).or_default().push((s, e));
    }
    let existing_e: Vec<(i32, NaiveDateTime, NaiveDateTime)> = sqlx::query_as(
        r#"SELECT "RoomID", "Start", "End" FROM eventbookings WHERE "EbookStatus" != 'Cancelled' AND "Start" < $2 AND "End" > $1"#,
    )
    .bind(range_start)
    .bind(range_end)
    .fetch_all(&mut *tx)
    .await?;
    for (rid, s, e) in existing_e {
        occupied.entry(rid).or_default().push((s, e));
    }

    let mut rng = match args.seed {
        Some(s) => StdRng::seed_from_u64(s),
        None => StdRng::from_os_rng(),
    };
    let total_days = (end_date - start_date).num_days() + 1;
    let now = now_myt();
    let max_attempts = args.count.saturating_mul(10).max(10);

    let mut inserted_rooms = 0usize;
    let mut inserted_events = 0usize;
    let mut skipped_conflicts = 0usize;

    for _ in 0..max_attempts {
        if inserted_rooms + inserted_events >= args.count {
            break;
        }
        let want_room = if normal_rooms.is_empty() {
            false
        } else if event_rooms.is_empty() {
            true
        } else {
            rng.random::<f64>() < args.ratio
        };

        let room_id = if want_room {
            normal_rooms[rng.random_range(0..normal_rooms.len())]
        } else {
            event_rooms[rng.random_range(0..event_rooms.len())]
        };

        let day_offset = rng.random_range(0..total_days);
        let day = start_date + TimeDelta::days(day_offset);
        let start_hour: u32 = rng.random_range(8..19);
        let dur_hours: i64 = rng.random_range(1..=2);
        let start_dt = day.and_hms_opt(start_hour, 0, 0).expect("valid hour");
        let end_dt = start_dt + TimeDelta::hours(dur_hours);

        let room_slots = occupied.entry(room_id).or_default();
        if room_slots
            .iter()
            .any(|&(s, e)| overlaps(start_dt, end_dt, s, e))
        {
            skipped_conflicts += 1;
            continue;
        }
        room_slots.push((start_dt, end_dt));

        let use_student = if students.is_empty() {
            false
        } else if staff.is_empty() {
            true
        } else {
            rng.random_bool(0.7)
        };
        let (stud_id, staff_id) = if use_student {
            (
                Some(students[rng.random_range(0..students.len())].clone()),
                None,
            )
        } else {
            (None, Some(staff[rng.random_range(0..staff.len())].clone()))
        };

        let status = pick_status(start_dt, end_dt, now, &mut rng);
        let method = if rng.random_bool(0.5) { "Face" } else { "QR" };

        if want_room {
            let purpose = format!(
                "{SEED_TAG} {}",
                ROOM_PURPOSES[rng.random_range(0..ROOM_PURPOSES.len())]
            );
            if args.dry_run {
                println!(
                    "[dry-run] ROOM room={room_id} user={:?}/{:?} {start_dt}..{end_dt} status={status:?} {purpose}",
                    stud_id, staff_id
                );
            } else {
                sqlx::query(
                    r#"INSERT INTO roombookings ("RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus", "CheckInMethod")
                       VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
                )
                .bind(room_id)
                .bind(&stud_id)
                .bind(&staff_id)
                .bind(start_dt)
                .bind(end_dt)
                .bind(&purpose)
                .bind(status)
                .bind(method)
                .execute(&mut *tx)
                .await?;
            }
            inserted_rooms += 1;
        } else {
            let purpose = format!(
                "{SEED_TAG} {}",
                EVENT_PURPOSES[rng.random_range(0..EVENT_PURPOSES.len())]
            );
            if args.dry_run {
                println!(
                    "[dry-run] EVENT room={room_id} user={:?}/{:?} {start_dt}..{end_dt} status={status:?} {purpose}",
                    stud_id, staff_id
                );
            } else {
                sqlx::query(
                    r#"INSERT INTO eventbookings ("RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "AddDetail", "EbookStatus", "CheckInMethod")
                       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
                )
                .bind(room_id)
                .bind(&stud_id)
                .bind(&staff_id)
                .bind(start_dt)
                .bind(end_dt)
                .bind(&purpose)
                .bind("Seeded event booking")
                .bind(status)
                .bind(method)
                .execute(&mut *tx)
                .await?;
            }
            inserted_events += 1;
        }
    }

    if args.dry_run {
        println!(
            "[dry-run] summary: planned_rooms={inserted_rooms}, planned_events={inserted_events}, skipped_conflicts={skipped_conflicts}"
        );
    } else {
        tx.commit().await?;
        println!(
            "Seeded: roombookings={inserted_rooms}, eventbookings={inserted_events}, skipped_conflicts={skipped_conflicts}, cleared_rooms={deleted_rooms}, cleared_events={deleted_events}"
        );
    }

    Ok(())
}
