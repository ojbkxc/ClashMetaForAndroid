// Offline harness for the exact production handoff; no Android, network or
// root privileges required. The mock Go receiver consumes the owned duplicate
// even on failed start, as it can do on a real post-open error.
#define _GNU_SOURCE
#include <assert.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef int jint;
typedef void *jobject;
typedef const char *jstring;
struct JNITable;
typedef const struct JNITable *JNIEnv;

static int stringCalls, refs, globalRefs, starts, transferred, failString;
static bool failGlobal, failGlobalPending, pending, failStart;
static int borrowed;

static const char *get_utf(JNIEnv *env, jstring s, void *unused) {
    (void)env; (void)unused;
    ++stringCalls;
    if (stringCalls == failString) {
        pending = true;
        return NULL;
    }
    ++refs;
    return s;
}

static void release_utf(JNIEnv *env, jstring s, const char *p) {
    (void)env;
    assert(s == p);
    assert(refs > 0);
    --refs;
}

static bool exception_check(JNIEnv *env) {
    (void)env;
    return pending;
}

struct JNITable {
    const char *(*GetStringUTFChars)(JNIEnv *, jstring, void *);
    void (*ReleaseStringUTFChars)(JNIEnv *, jstring, const char *);
    bool (*ExceptionCheck)(JNIEnv *);
};

static jobject new_global_mock(jobject cb) {
    if (failGlobal) {
        pending = failGlobalPending;
        return NULL;
    }
    ++globalRefs;
    return cb;
}

static void del_global_mock(jobject cb) {
    assert(cb != NULL && globalRefs == 1);
    --globalRefs;
}

#define new_global(cb) new_global_mock(cb)
#define del_global(cb) del_global_mock(cb)

static jint startTun(int fd, const char *stack, const char *gateway,
                     const char *portal, const char *dns, jobject cb) {
    assert(!pending && refs == 4 && globalRefs == 1);
    assert(fd >= 3 && fd != borrowed);
    assert(fcntl(fd, F_GETFD) & FD_CLOEXEC);
    assert(fcntl(borrowed, F_GETFD) >= 0);
    assert(!strcmp(stack, "system") && !strcmp(gateway, "172.19.0.1/30"));
    assert(!strcmp(portal, "172.19.0.2") && !strcmp(dns, "0.0.0.0"));
    ++starts;
    transferred = fd;
    assert(close(fd) == 0);
    del_global_mock(cb);
    return failStart ? 1 : 0;
}

#include "tun_handoff.h"

static void reset(void) {
    assert(refs == 0 && globalRefs == 0);
    stringCalls = starts = failString = 0;
    pending = failGlobal = failGlobalPending = failStart = false;
    transferred = -1;
}

static jint run(JNIEnv *env, int fd) {
    return start_borrowed_tun(env, fd, "system", "172.19.0.1/30",
                             "172.19.0.2", "0.0.0.0", (jobject)1);
}

int main(void) {
    const struct JNITable table = {get_utf, release_utf, exception_check};
    JNIEnv env = &table;
    int pipefd[2];
    assert(pipe(pipefd) == 0);
    borrowed = pipefd[0];

    for (int i = 1; i <= 4; ++i) {
        reset(); failString = i;
        assert(run(&env, borrowed) == 1 && pending && starts == 0);
        assert(refs == 0 && globalRefs == 0 && fcntl(borrowed, F_GETFD) >= 0);
    }
    for (int i = 0; i <= 1; ++i) {
        reset(); failGlobal = true; failGlobalPending = i != 0;
        assert(run(&env, borrowed) == 1 && pending == failGlobalPending && starts == 0);
        assert(refs == 0 && globalRefs == 0 && fcntl(borrowed, F_GETFD) >= 0);
    }
    reset();
    assert(run(&env, -1) == 1 && starts == 0 && stringCalls == 0);
    reset();
    assert(start_borrowed_tun(&env, borrowed, NULL, "g", "p", "d", (jobject)1) == 1);
    assert(starts == 0 && stringCalls == 0);

    reset();
    int invalid = fcntl(borrowed, F_DUPFD_CLOEXEC, 3);
    assert(invalid >= 0 && close(invalid) == 0);
    assert(run(&env, invalid) == 1 && !pending && starts == 0);
    assert(refs == 0 && globalRefs == 0 && fcntl(borrowed, F_GETFD) >= 0);

    for (int i = 0; i <= 1; ++i) {
        reset(); failStart = i != 0;
        assert(run(&env, borrowed) == i && starts == 1 && !pending);
        assert(refs == 0 && globalRefs == 0 && fcntl(borrowed, F_GETFD) >= 0);
        assert(fcntl(transferred, F_GETFD) == -1);
    }
    assert(close(pipefd[0]) == 0 && close(pipefd[1]) == 0);
    puts("11 TUN JNI ownership scenarios passed");
    return 0;
}
