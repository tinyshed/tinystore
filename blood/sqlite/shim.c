/* Small helpers for the parts of SQLite's C API that Blood can't call itself. */
#include <stdlib.h>
#include <string.h>
#include "sqlite3.h"

int ts_bind_blob(sqlite3_stmt *statement, int at, const unsigned char *bytes, size_t len) {
    /* An empty slice comes as a null pointer, and SQLite would store NULL. */
    if (len == 0) return sqlite3_bind_zeroblob(statement, at, 0);
    return sqlite3_bind_blob64(statement, at, bytes, len, SQLITE_TRANSIENT);
}

int ts_bind_text(sqlite3_stmt *statement, int at, const unsigned char *text, size_t len) {
    return sqlite3_bind_text64(statement, at, len == 0 ? "" : (const char *)text, len, SQLITE_TRANSIENT, SQLITE_UTF8);
}

void ts_column_copy(sqlite3_stmt *statement, int at, unsigned char *into, size_t len) {
    const void *bytes = sqlite3_column_blob(statement, at);
    if (bytes && len) memcpy(into, bytes, len);
}

size_t ts_message_copy(sqlite3 *db, unsigned char *into, size_t len) {
    const char *message = sqlite3_errmsg(db);
    size_t has = strlen(message);
    if (has > len) has = len;
    memcpy(into, message, has);
    return has;
}

static int keep_frames(void *frames, sqlite3 *db, const char *name, int now) {
    (void)db; (void)name;
    *(int *)frames = now;
    return SQLITE_OK;
}

/* Turns off SQLite's automatic checkpoint, which would run inside a commit and
 * make every waiting write wait. We only remember how long the WAL is, and
 * checkpoint later. */
int ts_watch_wal(sqlite3 *db) {
    int *frames = calloc(1, sizeof *frames);
    if (!frames) return SQLITE_NOMEM;
    sqlite3_wal_hook(db, keep_frames, frames);
    return sqlite3_set_clientdata(db, "tinystore wal", frames, free);
}

/* How long the last commit left the WAL. Asking resets it, so a commit that
 * failed says 0 rather than the length of the one before. */
int ts_take_wal_frames(sqlite3 *db) {
    int *kept = sqlite3_get_clientdata(db, "tinystore wal");
    if (!kept) return 0;
    int frames = *kept;
    *kept = 0;
    return frames;
}

/* Compiles exactly one statement. SQLite itself compiles the first one and
 * silently skips the rest of the text, so we refuse a text with more. */
int ts_prepare(sqlite3 *db, const char *sql, unsigned flags, sqlite3_stmt **statement) {
    const char *rest = NULL;
    sqlite3_stmt *compiled = NULL;
    int code = sqlite3_prepare_v3(db, sql, -1, flags, &compiled, &rest);
    if (code != SQLITE_OK) return code;
    while (*rest == ' ' || *rest == '\n' || *rest == '\r' || *rest == '\t' || *rest == ';') rest++;
    if (*rest != 0 || compiled == NULL) {
        sqlite3_finalize(compiled);
        return SQLITE_MISUSE;
    }
    *statement = compiled;
    return SQLITE_OK;
}
