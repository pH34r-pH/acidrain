//! Token usage per turn, straight from T3 Code's own database. Read-only, through the SQLite that ships with Windows.
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: i32, vfs: *const c_char) -> i32;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: i32) -> i32;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: i32, stmt: *mut *mut c_void, tail: *mut *const c_char) -> i32;
    fn sqlite3_step(stmt: *mut c_void) -> i32;
    fn sqlite3_column_double(stmt: *mut c_void, col: i32) -> f64;
    fn sqlite3_column_text(stmt: *mut c_void, col: i32) -> *const c_char;
    fn sqlite3_finalize(stmt: *mut c_void) -> i32;
    fn sqlite3_close(db: *mut c_void) -> i32;
}
const READ_ONLY: i32 = 1;
const ROW: i32 = 100;
const DONE: i32 = 101;

pub struct Turn {
    pub at: f64,
    /// T3's name for the provider, such as codex or claudeAgent
    pub driver: String,
    pub model: String,
    /// Fresh input, cache read, cache write, output
    pub tok: [f64; 4],
}

/// Turns finished in the last 28 days. None when there is no T3 or its tables have changed.
pub fn turns(db: &Path) -> Option<Vec<Turn>> {
    // T3 counts cached tokens inside inputTokens.
    let sql = CString::new(
        "SELECT unixepoch(completed_at), driver, model, max(input - hit - made, 0), hit, made, output FROM (
           SELECT t.completed_at,
             json_extract(t.payload_json, '$.nativeTurnRef.driver') driver,
             coalesce(json_extract(t.payload_json, '$.turnTokenUsage.models[0]'), json_extract(r.payload_json, '$.modelSelection.model')) model,
             json_extract(t.payload_json, '$.turnTokenUsage.inputTokens') input,
             ifnull(json_extract(t.payload_json, '$.turnTokenUsage.cachedInputTokens'), 0) hit,
             ifnull(json_extract(t.payload_json, '$.turnTokenUsage.cacheCreationTokens'), 0) made,
             ifnull(json_extract(t.payload_json, '$.turnTokenUsage.outputTokens'), 0) output
           FROM orchestration_v2_projection_provider_turns t
           LEFT JOIN orchestration_v2_projection_run_attempts a ON a.attempt_id = t.run_attempt_id
           LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = a.run_id
           WHERE t.completed_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-29 days'))
         WHERE input IS NOT NULL",
    )
    .ok()?;
    let file = CString::new(db.to_str()?).ok()?;
    let (mut h, mut st) = (null_mut(), null_mut());
    // SAFETY: every handle is checked before use and closed once; column text is copied before the next step.
    unsafe {
        let mut out = None;
        if sqlite3_open_v2(file.as_ptr(), &mut h, READ_ONLY, null()) == 0 {
            sqlite3_busy_timeout(h, 3000);
            if sqlite3_prepare_v2(h, sql.as_ptr(), -1, &mut st, null_mut()) == 0 {
                let text = |c: i32| {
                    let p = sqlite3_column_text(st, c);
                    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
                };
                let n = |c: i32| sqlite3_column_double(st, c);
                let mut v = vec![];
                let end = loop {
                    match sqlite3_step(st) {
                        ROW => v.push(Turn { at: n(0), driver: text(1), model: text(2), tok: [n(3), n(4), n(5), n(6)] }),
                        end => break end,
                    }
                };
                out = (end == DONE).then_some(v);
            }
            sqlite3_finalize(st);
        }
        sqlite3_close(h);
        out
    }
}
