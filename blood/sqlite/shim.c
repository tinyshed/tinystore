/* Small helpers for the parts of SQLite's C API that Blood can't call itself. */
#ifndef _WIN32
#include <pthread.h>
#endif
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

#ifndef _WIN32
/* SQLite's locks, replaced.
 *
 * Every read takes its file's lock twice, for well under a microsecond. The
 * standard lock puts a waiting thread to sleep at once, and waking it takes
 * far longer than the read did, so several readers were slower than one. Ours
 * looks again a few hundred times before it goes to sleep. */
struct sqlite3_mutex {
    pthread_mutex_t lock;
};

enum { STATIC_LOCKS = 16, SPINS = 300 };
static sqlite3_mutex static_locks[STATIC_LOCKS];

static void make_lock(sqlite3_mutex *mutex, int recursive) {
    pthread_mutexattr_t kind;
    pthread_mutexattr_init(&kind);
    pthread_mutexattr_settype(&kind, recursive ? PTHREAD_MUTEX_RECURSIVE : PTHREAD_MUTEX_NORMAL);
    pthread_mutex_init(&mutex->lock, &kind);
    pthread_mutexattr_destroy(&kind);
}

static int locks_start(void) {
    static int made;
    if (!made) {
        for (int i = 0; i < STATIC_LOCKS; i++) make_lock(&static_locks[i], 0);
        made = 1;
    }
    return SQLITE_OK;
}

static int locks_stop(void) { return SQLITE_OK; }

static sqlite3_mutex *lock_new(int kind) {
    /* 0 is a plain one, 1 a recursive one, the rest are SQLite's shared ones */
    if (kind > 1) return kind - 2 < STATIC_LOCKS ? &static_locks[kind - 2] : NULL;
    sqlite3_mutex *mutex = malloc(sizeof *mutex);
    if (mutex) make_lock(mutex, kind == SQLITE_MUTEX_RECURSIVE);
    return mutex;
}

static void lock_free(sqlite3_mutex *mutex) {
    pthread_mutex_destroy(&mutex->lock);
    free(mutex);
}

static int lock_try(sqlite3_mutex *mutex) {
    return pthread_mutex_trylock(&mutex->lock) == 0 ? SQLITE_OK : SQLITE_BUSY;
}

static void lock_enter(sqlite3_mutex *mutex) {
    for (int i = 0; i < SPINS; i++) {
        if (pthread_mutex_trylock(&mutex->lock) == 0) return;
        __builtin_ia32_pause();
    }
    pthread_mutex_lock(&mutex->lock);
}

static void lock_leave(sqlite3_mutex *mutex) { pthread_mutex_unlock(&mutex->lock); }

static pthread_once_t set_up = PTHREAD_ONCE_INIT;

static void use_our_locks(void) {
    static const sqlite3_mutex_methods ours = {
        locks_start, locks_stop, lock_new, lock_free, lock_enter, lock_try, lock_leave, NULL, NULL,
    };
    sqlite3_config(SQLITE_CONFIG_MUTEX, &ours);
}

#endif

/* Opens a file, with our locks from the first one on: SQLite takes them only
 * before it starts. On Windows it keeps its own for now. */
int ts_open(const char *path, sqlite3 **db, int flags) {
#ifndef _WIN32
    pthread_once(&set_up, use_our_locks);
#endif
    return sqlite3_open_v2(path, db, flags, NULL);
}
