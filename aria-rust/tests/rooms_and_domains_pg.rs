use std::env;

use aria_rust::{
    config::now_myt,
    domain::{
        access_log::{CreateAccessLogInput, create_access_log, list_access_logs},
        auth::{AccountStatus, AuthenticatedUser, UserRole},
        room::{
            CreateRoomInput, RoomStatus, UpdateRoomInput, create_room, delete_room,
            list_rooms_with_status, update_room,
        },
        supporting::{
            CreateAnnouncementInput, CreateDemoVisitLogInput, CreateFeedbackInput,
            CreateReportInput, create_announcement, create_demo_visit_log, create_feedback,
            create_report, list_announcements, list_demo_visit_logs, list_feedback, list_reports,
        },
    },
};
use sqlx::PgPool;

async fn connect_test_pg() -> Option<PgPool> {
    let url = env::var("TEST_DATABASE_URL")
        .or_else(|_| env::var("DATABASE_URL"))
        .ok()?;
    Some(PgPool::connect(&url).await.expect("connect to Postgres"))
}

#[tokio::test]
async fn rooms_crud_and_supporting_domains_round_trip() {
    let Some(pool) = connect_test_pg().await else {
        eprintln!("SKIPPING: set TEST_DATABASE_URL or DATABASE_URL to run domain Postgres tests");
        return;
    };

    let pass_hash = bcrypt::hash("secret123", bcrypt::DEFAULT_COST).expect("bcrypt");
    sqlx::query(
        r#"
        INSERT INTO admin ("AdminID", "AdminPassword", "AdminName", "AdminEmail", "AdminContactNum")
        VALUES ('DOM_ADMIN_1', $1, 'Domain Admin', 'dom.admin@aria.test', '0123456789')
        ON CONFLICT ("AdminID") DO NOTHING
        "#,
    )
    .bind(&pass_hash)
    .execute(&pool)
    .await
    .expect("seed admin");

    sqlx::query(
        r#"
        INSERT INTO student ("StudID", "StudPassword", "StudName", "StudEmail", "StudContactNum", "AccountStatus")
        VALUES ('DOM_STUD_1', $1, 'Domain Student', 'dom.stud@aria.test', '0123456789', 'Approved'::account_status)
        ON CONFLICT ("StudID") DO NOTHING
        "#,
    )
    .bind(&pass_hash)
    .execute(&pool)
    .await
    .expect("seed student");

    // Room CRUD + live status query.
    let room = create_room(
        &pool,
        "DOM_ADMIN_1",
        CreateRoomInput {
            room_name: "Domain Test Lab".to_string(),
            room_info: Some("Test info".to_string()),
            room_type: Some("Lab".to_string()),
            room_status: Some(RoomStatus::Available),
            room_img: None,
        },
    )
    .await
    .expect("create room");

    let updated = update_room(
        &pool,
        room.room_id,
        UpdateRoomInput {
            room_name: None,
            room_info: Some("Updated info".to_string()),
            room_type: None,
            room_status: Some(RoomStatus::Maintenance),
            room_img: None,
        },
    )
    .await
    .expect("update room");
    assert_eq!(updated.room_status, RoomStatus::Maintenance);

    let live_rooms = list_rooms_with_status(&pool, Some("Lab"), now_myt())
        .await
        .expect("list rooms with status");
    assert!(
        live_rooms
            .iter()
            .any(|r| r.room_id == room.room_id && r.room_status == RoomStatus::Maintenance)
    );

    // Access log round-trip.
    let log = create_access_log(
        &pool,
        CreateAccessLogInput {
            room_id: room.room_id,
            stud_id: Some("DOM_STUD_1".to_string()),
            staff_id: None,
            status: 1,
            timestamp: None,
        },
    )
    .await
    .expect("create access log");
    let logs = list_access_logs(&pool).await.expect("list access logs");
    assert!(logs.iter().any(|l| l.rma_id == log.rma_id));

    // Announcement, Feedback, Report, DemoVisitLog round-trip.
    let ann = create_announcement(
        &pool,
        "DOM_ADMIN_1",
        CreateAnnouncementInput {
            title: "Test Notice".to_string(),
            content: "Hello ARIA".to_string(),
        },
    )
    .await
    .expect("create announcement");
    assert!(
        list_announcements(&pool)
            .await
            .expect("list announcements")
            .iter()
            .any(|a| a.announce_id == ann.announce_id)
    );

    let stud_actor = AuthenticatedUser {
        user_id: "DOM_STUD_1".to_string(),
        name: "Domain Student".to_string(),
        email: "dom.stud@aria.test".to_string(),
        role: UserRole::Student,
        account_status: AccountStatus::Approved,
    };
    let fb = create_feedback(
        &pool,
        &stud_actor,
        CreateFeedbackInput {
            subject: "AC".to_string(),
            content: "Works well".to_string(),
        },
    )
    .await
    .expect("create feedback");
    assert!(
        list_feedback(&pool)
            .await
            .expect("list feedback")
            .iter()
            .any(|f| f.feedback_id == fb.feedback_id)
    );

    let rpt = create_report(
        &pool,
        CreateReportInput {
            report_title: Some("Monthly Summary".to_string()),
            room_id: Some(room.room_id),
            total_num_bookings: Some(5),
            total_hours_booked: Some(8.5),
            month_year: None,
            stud_id: None,
            staff_id: None,
            subject: None,
            content: None,
        },
    )
    .await
    .expect("create report");
    assert!(
        list_reports(&pool)
            .await
            .expect("list reports")
            .iter()
            .any(|r| r.report_id == rpt.report_id)
    );

    let visit = create_demo_visit_log(
        &pool,
        CreateDemoVisitLogInput {
            guest_id: "GUEST_DOM_1".to_string(),
            action: "enroll".to_string(),
            message: "Enrolled".to_string(),
            ip_address: Some("127.0.0.1".to_string()),
        },
    )
    .await
    .expect("create demo visit");
    assert!(
        list_demo_visit_logs(&pool)
            .await
            .expect("list demo visits")
            .iter()
            .any(|v| v.id == visit.id)
    );

    // Cleanup child rows before deleting room.
    sqlx::query(r#"DELETE FROM roomaccesslog WHERE "rmaID" = $1"#)
        .bind(log.rma_id)
        .execute(&pool)
        .await
        .expect("cleanup access log");
    sqlx::query(r#"DELETE FROM report WHERE "ReportID" = $1"#)
        .bind(rpt.report_id)
        .execute(&pool)
        .await
        .expect("cleanup report");
    sqlx::query(r#"DELETE FROM announcement WHERE "AnnounceID" = $1"#)
        .bind(ann.announce_id)
        .execute(&pool)
        .await
        .expect("cleanup announcement");
    sqlx::query(r#"DELETE FROM feedback WHERE "FeedbackID" = $1"#)
        .bind(fb.feedback_id)
        .execute(&pool)
        .await
        .expect("cleanup feedback");
    sqlx::query("DELETE FROM demo_visit_log WHERE id = $1")
        .bind(visit.id)
        .execute(&pool)
        .await
        .expect("cleanup demo visit");
    delete_room(&pool, room.room_id).await.expect("delete room");
}
