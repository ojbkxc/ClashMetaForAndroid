#include <jni.h>
#include <stdint.h>
#include <stddef.h>
#include <string.h>

#include "bridge_helper.h"
#include "libclash.h"
#include "jni_helper.h"
#include "tun_handoff.h"
#include "trace.h"

#include "version.h" // 添加当前编译core版本号变量


JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeInit(JNIEnv *env, jobject thiz,
                                                          jstring home,
                                                          jstring version_name, jint sdk_version) {
    TRACE_METHOD();

    scoped_string _home = get_string(home);
    scoped_string _version_name = get_string(version_name);
    char* _git_version = make_String(GIT_VERSION);

    coreInit(_home, _version_name, _git_version, sdk_version);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeInitImportOnly(JNIEnv *env, jobject thiz,
    jstring home, jstring version) {
    scoped_string dir = get_string(home);
    scoped_string ver = get_string(version);
    coreInitImportOnly(dir, ver);
}

// Private same-process Rust preparation, not a binder-facing API. Byte arrays
// avoid JNI modified UTF-8 corrupting subscription node names or the JSON wire.
JNIEXPORT jbyteArray JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativePrepareRustLocalPolicyBytes(
        JNIEnv *env, jobject thiz, jbyteArray path, jbyteArray request) {
    if (!path || !request) return NULL;
    jsize path_len = (*env)->GetArrayLength(env, path);
    jsize request_len = (*env)->GetArrayLength(env, request);
    if (path_len <= 0 || path_len > 4096 || request_len <= 0 || request_len > (384 << 10))
        return NULL;
    jbyte *p = (*env)->GetByteArrayElements(env, path, NULL);
    if (!p) return NULL;
    jbyte *q = (*env)->GetByteArrayElements(env, request, NULL);
    if (!q) {
        (*env)->ReleaseByteArrayElements(env, path, p, JNI_ABORT);
        return NULL;
    }
    char *response = prepareRustLocalPolicy(p, path_len, q, request_len);
    (*env)->ReleaseByteArrayElements(env, request, q, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, path, p, JNI_ABORT);
    if (!response) return NULL;
    const size_t cap = (16u << 20);
    size_t len = strnlen(response, cap + 1);
    jbyteArray result = NULL;
    if (len <= cap) {
        result = (*env)->NewByteArray(env, (jsize)len);
        if (result) (*env)->SetByteArrayRegion(env, result, 0, (jsize)len, (const jbyte *)response);
    }
    volatile char *clear = response;
    for (size_t i = 0; i < len; i++) clear[i] = 0;
    free(response);
    return (*env)->ExceptionCheck(env) ? NULL : result;
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeRustProfileCheck(JNIEnv *env, jobject thiz, jstring path) {
    scoped_string dir = get_string(path);
    scoped_string response = rustProfileCheck(dir);
    return new_string(response);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeReset(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    reset();
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeForceGc(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    forceGc();
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeSuspend(JNIEnv *env, jobject thiz,
                                                             jboolean suspended) {
    TRACE_METHOD();

    suspend((int) suspended);
}


JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryTunnelState(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    scoped_string response = queryTunnelState();

    return new_string(response);
}

JNIEXPORT jlong JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryTrafficNow(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    uint64_t upload = 0l, download = 0l;

    queryNow(&upload, &download);

    return (jlong) (down_scale_traffic(upload) << 32u | down_scale_traffic(download));
}

JNIEXPORT jlong JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryTrafficTotal(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    uint64_t upload = 0l, download = 0l;

    queryTotal(&upload, &download);

    return (jlong) (down_scale_traffic(upload) << 32u | down_scale_traffic(download));
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeActiveTrafficSnapshot(JNIEnv *env, jobject thiz) {
    scoped_string response = queryActiveTrafficSnapshot();
    return new_string(response);
}

// Raw receipt stays in this process. No JNI exception descriptions, logs,
// fallback traffic test, or unbounded allocation. JSON is UTF-8, not JNI MUTF-8.
JNIEXPORT jbyteArray JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeReadGoActiveConnectionSnapshot(JNIEnv *env, jobject thiz) {
    scoped_string response = queryActiveConnectionSnapshot();
    const size_t limit = 8u * 1024u * 1024u;
    if (response == NULL) return NULL;
    size_t length = strnlen(response, limit + 1u);
    if (length == 0 || length > limit) return NULL;
    jbyteArray bytes = (*env)->NewByteArray(env, (jsize) length);
    if (bytes == NULL || (*env)->ExceptionCheck(env)) return NULL;
    (*env)->SetByteArrayRegion(env, bytes, 0, (jsize) length, (const jbyte *) response);
    if ((*env)->ExceptionCheck(env)) return NULL;
    return bytes;
}

// Compile the actual c-shared generated libclash.h contract, not a hand-made
// forward declaration. A stale header or incompatible Go export fails ARM64 C compilation.
_Static_assert(__builtin_types_compatible_p(__typeof__(&queryGoRankingHistoryCombined),
    char *(*)(const char *, uint64_t)), "Go history CGo ABI mismatch");
_Static_assert(sizeof(jlong) == sizeof(uint64_t), "Go history generation width mismatch");
// Fixed typed input: canonical ASCII UUID and positive Java Long generation.
// Raw combined JSON stays in the core process. No JNI MUTF-8 or unbounded read.
JNIEXPORT jbyteArray JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeReadGoRankingHistoryCombined(
        JNIEnv *env, jobject thiz, jbyteArray profile_bytes, jlong generation) {
    if (profile_bytes == NULL || generation <= 0 ||
        (*env)->GetArrayLength(env, profile_bytes) != 36) return NULL;
    char profile[37] = {0};
    (*env)->GetByteArrayRegion(env, profile_bytes, 0, 36, (jbyte *)profile);
    if ((*env)->ExceptionCheck(env)) return NULL;
    for (size_t i = 0; i < 36; ++i) {
        char c = profile[i];
        if (i == 8 || i == 13 || i == 18 || i == 23) {
            if (c != '-') return NULL;
        } else if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) return NULL;
    }
    scoped_string response = queryGoRankingHistoryCombined(profile, (uint64_t)generation);
    const size_t limit = 2u * 1024u * 1024u;
    if (response == NULL) return NULL;
    size_t length = strnlen(response, limit + 1u);
    jbyteArray result = NULL;
    if (length > 0 && length <= limit) {
        result = (*env)->NewByteArray(env, (jsize)length);
        if (result && !(*env)->ExceptionCheck(env))
            (*env)->SetByteArrayRegion(env, result, 0, (jsize)length, (const jbyte *)response);
    }
    volatile char *clear = response;
    for (size_t i = 0; i < length; ++i) clear[i] = 0;
    return (*env)->ExceptionCheck(env) ? NULL : result;
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeNotifyDnsChanged(JNIEnv *env, jobject thiz,
                                                                      jstring dns_list,
                                                                      jboolean reset_connections) {
    TRACE_METHOD();

    scoped_string _dns_list = get_string(dns_list);

    notifyDnsChanged(_dns_list, (int) reset_connections);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeNotifyNetworkChanged(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    notifyNetworkChanged();
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeNotifyTimeZoneChanged(JNIEnv *env, jobject thiz,
                                                                           jstring name, jint offset) {
    TRACE_METHOD();

    scoped_string _name = get_string(name);

    notifyTimeZoneChanged(_name, offset);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeNotifyInstalledAppChanged(JNIEnv *env,
                                                                               jobject thiz,
                                                                               jstring uid_list) {
    TRACE_METHOD();

    scoped_string _uid_list = get_string(uid_list);

    notifyInstalledAppsChanged(_uid_list);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeSetNodeProbeNetwork(JNIEnv *env, jobject thiz, jobject callback) {
    jobject global = (*env)->NewGlobalRef(env, callback);
    if (global == NULL) {
        clearNodeProbeNetwork();
        return;
    }
    // The Go-owned callback lifetime releases this global reference, including
    // when a network change retires it during a running probe.
    setNodeProbeNetwork(global);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeClearNodeProbeNetwork(JNIEnv *env, jobject thiz) {
    clearNodeProbeNetwork();
}

JNIEXPORT jint JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeStartTun(JNIEnv *env, jobject thiz,
                                                              jint fd,
                                                              jstring stack,
                                                              jstring gateway,
                                                              jstring portal,
                                                              jstring dns,
                                                              jobject cb) {
    TRACE_METHOD();

    return start_borrowed_tun(env, fd, stack, gateway, portal, dns, cb);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeStopTun(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    stopTun();
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeStartHttp(JNIEnv *env, jobject thiz,
                                                               jstring listen_at) {
    TRACE_METHOD();

    scoped_string _listen_at = get_string(listen_at);

    scoped_string listened = startHttp(_listen_at);

    if (listened == NULL)
        return NULL;

    return new_string(listened);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeStopHttp(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    stopHttp();
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryGroupNames(JNIEnv *env, jobject thiz,
                                                                     jboolean exclude_not_selectable) {
    TRACE_METHOD();

    scoped_string response = queryGroupNames((int) exclude_not_selectable);

    return new_string(response);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryGroup(JNIEnv *env, jobject thiz,
                                                                jstring name, jstring mode) {
    TRACE_METHOD();

    scoped_string _name = get_string(name);
    scoped_string _mode = get_string(mode);

    scoped_string response = queryGroup(_name, _mode);

    if (response == NULL)
        return NULL;

    return new_string(response);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryProxyGroupSelections(JNIEnv *env, jobject thiz,
                                                                              jstring parent, jstring names_json) {
    TRACE_METHOD();
    scoped_string _parent = get_string(parent);
    scoped_string _names_json = get_string(names_json);
    scoped_string response = queryProxyGroupSelections(_parent, _names_json);
    return new_string(response);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQuerySelectedHomeProxy(JNIEnv *env, jobject thiz, jstring group) {
    TRACE_METHOD();
    scoped_string _group = get_string(group);
    scoped_string response = querySelectedHomeProxy(_group);
    return response == NULL ? NULL : new_string(response);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeHealthCheck(JNIEnv *env, jobject thiz,
                                                                 jobject completable,
                                                                 jstring name) {
    TRACE_METHOD();

    jobject _completable = new_global(completable);
    scoped_string _name = get_string(name);

    healthCheck(_completable, _name);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeRetestNode(JNIEnv *env, jobject thiz,
                                                               jobject completable, jstring name, jstring id,
                                                               jboolean combined) {
    TRACE_METHOD();
    jobject future = new_global(completable);
    scoped_string group = get_string(name);
    scoped_string node = get_string(id);
    retestNode(future, group, node, combined == JNI_TRUE);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeHealthCheckAll(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    healthCheckAll();
}

JNIEXPORT jboolean JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativePatchSelector(JNIEnv *env, jobject thiz,
                                                                   jstring selector, jstring name) {
    TRACE_METHOD();

    scoped_string _selector = get_string(selector);
    scoped_string _name = get_string(name);

    return (jboolean) patchSelector(_selector, _name);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeLoad(JNIEnv *env, jobject thiz,
                                                          jobject completable, jstring path) {
    TRACE_METHOD();

    jobject _completable = new_global(completable);
    scoped_string _path = get_string(path);

    load(_completable, _path);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeLoadPurposeRoutes(JNIEnv *env, jobject thiz,
                                                                       jobject completable, jstring path,
                                                                       jstring policy) {
    TRACE_METHOD();
    jobject future = new_global(completable);
    scoped_string _path = get_string(path);
    scoped_string _policy = get_string(policy);
    loadPurposeRoutes(future, _path, _policy);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryPurposeRoutes(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();
    scoped_string result = queryPurposeRoutes();
    return new_string(result);
}

// Display-only installed static names; never log the config path or payload.
JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryHomeRegionNames(JNIEnv *env, jobject thiz, jstring path) {
    scoped_string _path = get_string(path);
    scoped_string result = queryHomeRegionNames(_path);
    return new_string(result);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryNodeShare(JNIEnv *env, jobject thiz,
                                                                   jstring path, jstring group, jstring id) {
    scoped_string _path = get_string(path);
    scoped_string _group = get_string(group);
    scoped_string _id = get_string(id);
    scoped_string result = queryNodeShare(_path, _group, _id);
    return new_string(result);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeExportNodeShare(JNIEnv *env, jobject thiz,
                                                                    jstring path, jstring group, jstring id, jstring ticket) {
    scoped_string _path = get_string(path);
    scoped_string _group = get_string(group);
    scoped_string _id = get_string(id);
    scoped_string _ticket = get_string(ticket);
    scoped_string result = exportNodeShare(_path, _group, _id, _ticket);
    return new_string(result);
}

// Static Rust File-profile export only; no TRACE_METHOD or credentials in logs.
JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryRustNodeShare(JNIEnv *env, jobject thiz,
                                                                       jstring path, jstring group, jstring name,
                                                                       jstring profileDigest) {
    scoped_string _path = get_string(path);
    scoped_string _group = get_string(group);
    scoped_string _name = get_string(name);
    scoped_string _profile_digest = get_string(profileDigest);
    scoped_string result = queryRustNodeShare(_path, _group, _name, _profile_digest);
    return new_string(result);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeExportRustNodeShare(JNIEnv *env, jobject thiz,
                                                                        jstring path, jstring group, jstring name,
                                                                        jstring profileDigest, jstring rowDigest) {
    scoped_string _path = get_string(path);
    scoped_string _group = get_string(group);
    scoped_string _name = get_string(name);
    scoped_string _profile_digest = get_string(profileDigest);
    scoped_string _row_digest = get_string(rowDigest);
    scoped_string result = exportRustNodeShare(_path, _group, _name, _profile_digest, _row_digest);
    return new_string(result);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeFetchAndValid(JNIEnv *env, jobject thiz,
                                                                   jobject callback,
                                                                   jstring path,
                                                                   jstring url, jboolean force) {
    TRACE_METHOD();

    jobject _completable = new_global(callback);
    scoped_string _path = get_string(path);
    scoped_string _url = get_string(url);

    fetchAndValid(_completable, _path, _url, force);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryProviders(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    scoped_string response = queryProviders();

    return new_string(response);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeUpdateProvider(JNIEnv *env, jobject thiz,
                                                                    jobject completable,
                                                                    jstring type,
                                                                    jstring name) {
    TRACE_METHOD();

    jobject _completable = new_global(completable);
    scoped_string _type = get_string(type);
    scoped_string _name = get_string(name);

    updateProvider(_completable, _type, _name);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeReadOverride(JNIEnv *env, jobject thiz,
                                                                  jint slot) {
    TRACE_METHOD();

    scoped_string response = readOverride(slot);

    return new_string(response);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeWriteOverride(JNIEnv *env, jobject thiz,
                                                                   jint slot,
                                                                   jstring content) {
    TRACE_METHOD();

    scoped_string _content = get_string(content);

    writeOverride(slot, _content);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeClearOverride(JNIEnv *env, jobject thiz,
                                                                   jint slot) {
    TRACE_METHOD();

    clearOverride(slot);
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeQueryConfiguration(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();

    scoped_string response = queryConfiguration();

    return new_string(response);
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeClearNetworkDiagnostics(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();
    clearNetworkDiagnostics();
}

JNIEXPORT void JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeSubscribeLogcat(JNIEnv *env, jobject thiz,
                                                                     jobject callback) {
    TRACE_METHOD();

    jobject _callback = new_global(callback);

    subscribeLogcat(_callback);
}


static jmethodID m_node_probe_bind_socket;
static jmethodID m_tun_interface_mark_socket;
static jmethodID m_tun_interface_query_socket_uid;
static jmethodID m_tun_interface_verified_app_owner_uid;
static jmethodID m_completable_complete;
static jmethodID m_completable_complete_exceptionally;
static jmethodID m_logcat_interface_received;
static jmethodID m_clash_exception;
static jmethodID m_fetch_callback_report;
static jmethodID m_fetch_callback_complete;
static jmethodID m_open;
static jmethodID m_get_message;
static jclass c_clash_exception;
static jclass c_content;
static jobject o_unit;

static int call_node_probe_bind_socket_impl(void *callback, int fd) {
    ATTACH_JNI();

    jboolean bound = (*env)->CallBooleanMethod(env, (jobject) callback,
                                               m_node_probe_bind_socket, (jint) fd);
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return 0;
    }
    return bound == JNI_TRUE;
}

static int call_tun_interface_mark_socket_impl(void *tun_interface, int fd) {
    TRACE_METHOD();

    ATTACH_JNI();

    jboolean excluded = (*env)->CallBooleanMethod(env, (jobject) tun_interface,
                                                   m_tun_interface_mark_socket, (jint) fd);
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return 0;
    }
    return excluded == JNI_TRUE;
}

// Go's IP:port representations are ordinarily ASCII (NewStringUTF is
// equivalent for ASCII). Avoid a temporary Java byte array plus String
// constructor on each address. Non-ASCII zone names retain the UTF-8
// conversion used by the rest of the bridge, not modified UTF-8 semantics.
static jstring new_socket_address(JNIEnv *env, const char *address) {
    if (address == NULL) return NULL;
    const unsigned char *p = (const unsigned char *) address;
    while (*p != 0 && *p < 0x80) ++p;
    if (*p == 0) return (*env)->NewStringUTF(env, address);

    // Restrict the temporary byte array's lifetime on the uncommon path.
    if ((*env)->PushLocalFrame(env, 4) != JNI_OK) return NULL;
    jstring result = new_string(address);
    return (jstring) (*env)->PopLocalFrame(env, result);
}

static int call_tun_interface_query_socket_uid_impl(void *tun_interface, int protocol,
                                                    const char *source, const char *target) {
    TRACE_METHOD();

    ATTACH_JNI();

    jint uid = -1;
    jstring src = new_socket_address(env, source);
    jstring dst = NULL;
    if (src != NULL && !(*env)->ExceptionCheck(env)) dst = new_socket_address(env, target);
    if (dst != NULL && !(*env)->ExceptionCheck(env)) {
        uid = (*env)->CallIntMethod(env, (jobject) tun_interface,
                                    m_tun_interface_query_socket_uid,
                                    (jint) protocol, src, dst);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        uid = -1;
    }
    // A thread already attached to the JVM may not detach on scope exit.
    if (src != NULL) (*env)->DeleteLocalRef(env, src);
    if (dst != NULL) (*env)->DeleteLocalRef(env, dst);
    return uid;
}

static int call_tun_interface_verified_app_owner_uid_impl(void *tun_interface, int protocol,
        const char *source, const char *target, const char *profile_id, const char *revision) {
    ATTACH_JNI();
    // Every value is bounded; identity strings are ASCII UUID/revision fields.
    // Retire all local references even on an already attached worker thread.
    if ((*env)->PushLocalFrame(env, 8) != JNI_OK) {
        if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
        return -1;
    }
    jint uid = -1;
    jstring src = new_socket_address(env, source);
    jstring dst = NULL, profile = NULL, rev = NULL;
    if (src != NULL && !(*env)->ExceptionCheck(env)) dst = new_socket_address(env, target);
    if (dst != NULL && !(*env)->ExceptionCheck(env)) profile = (*env)->NewStringUTF(env, profile_id);
    if (profile != NULL && !(*env)->ExceptionCheck(env)) rev = (*env)->NewStringUTF(env, revision);
    if (rev != NULL && !(*env)->ExceptionCheck(env) && m_tun_interface_verified_app_owner_uid != NULL) {
        uid = (*env)->CallIntMethod(env, (jobject) tun_interface,
            m_tun_interface_verified_app_owner_uid, (jint) protocol, src, dst, profile, rev);
    }
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        uid = -1;
    }
    (*env)->PopLocalFrame(env, NULL);
    return uid;
}

static void call_completable_complete_impl(void *completable, const char *exception) {
    TRACE_METHOD();

    ATTACH_JNI();

    if (exception == NULL) {
        (*env)->CallBooleanMethod(env,
                                  (jobject) completable,
                                  (jmethodID) m_completable_complete,
                                  (jobject) o_unit);
    } else {
        jthrowable _exception = (jthrowable)
                (*env)->NewObject(env,
                                  (jclass) c_clash_exception,
                                  (jmethodID) m_clash_exception,
                                  (jstring) new_string(exception)
                );

        (*env)->CallBooleanMethod(env,
                                  (jobject) completable,
                                  (jmethodID) m_completable_complete_exceptionally,
                                  (jobject) _exception);
    }
}

static void call_fetch_callback_report_impl(void *fetch_callback, const char *status_json) {
    TRACE_METHOD();

    ATTACH_JNI();

    jstring _status_json = new_string(status_json);

    (*env)->CallVoidMethod(env,
                           (jobject) fetch_callback,
                           (jmethodID) m_fetch_callback_report,
                           (jstring) _status_json);
}

static void call_fetch_callback_complete_impl(void *fetch_callback, const char *error) {
    TRACE_METHOD();

    ATTACH_JNI();

    jstring _error = NULL;

    if (error != NULL)
        _error = new_string(error);

    (*env)->CallVoidMethod(env,
                           (jobject) fetch_callback,
                           (jmethodID) m_fetch_callback_complete,
                           (jstring) _error);
}

static int call_logcat_interface_received_impl(void *callback, const char *payload) {
    TRACE_METHOD();

    ATTACH_JNI();

    jint status = (*env)->CallIntMethod(env,
                           (jobject) callback,
                           (jmethodID) m_logcat_interface_received,
                           (jstring) new_string(payload));

    if (jni_catch_exception(env)) {
        return 1;
    }

    return status == 0 || status == 2 ? status : 1;
}

static int open_content_impl(const char *url, char *error, int error_length) {
    TRACE_METHOD();

    ATTACH_JNI();

    int fd = (*env)->CallStaticIntMethod(env, c_content, m_open, new_string(url));

    if ((*env)->ExceptionCheck(env)) {
        jthrowable exception = (*env)->ExceptionOccurred(env);

        (*env)->ExceptionClear(env);

        jstring message = (jstring) (*env)->CallObjectMethod(
                env,
                (jthrowable) exception,
                (jmethodID) m_get_message
        );

        if (message == NULL) {
            strncpy(error, "unknown", error_length - 1);
        } else {
            scoped_string _message = get_string(message);

            strncpy(error, _message, error_length - 1);
        }

        return -1;
    }

    return fd;
}

static void release_jni_object_impl(void *obj) {
    TRACE_METHOD();

    ATTACH_JNI();

    del_global((jobject) obj);
}

JNIEXPORT jint JNICALL
JNI_OnLoad(JavaVM *vm, void *reserved) {
    TRACE_METHOD();

    JNIEnv *env = NULL;

    if ((*vm)->GetEnv(vm, (void **) &env, JNI_VERSION_1_6) != JNI_OK)
        return JNI_ERR;

    initialize_jni(vm, env);

    jclass c_node_probe = find_class("com/github/kr328/clash/core/bridge/NodeProbeNetwork");
    jclass c_tun_interface = find_class("com/github/kr328/clash/core/bridge/TunInterface");
    jclass c_completable = find_class("kotlinx/coroutines/CompletableDeferred");
    jclass c_fetch_callback = find_class("com/github/kr328/clash/core/bridge/FetchCallback");
    jclass c_logcat_interface = find_class("com/github/kr328/clash/core/bridge/LogcatInterface");
    jclass _c_clash_exception = find_class("com/github/kr328/clash/core/bridge/ClashException");
    jclass _c_content = find_class("com/github/kr328/clash/core/bridge/Content");
    jclass c_throwable = find_class("java/lang/Throwable");
    jclass c_unit = find_class("kotlin/Unit");

    m_node_probe_bind_socket = find_method(c_node_probe, "bindSocket", "(I)Z");
    m_tun_interface_mark_socket = find_method(c_tun_interface, "markSocket",
                                              "(I)Z");
    m_tun_interface_query_socket_uid = find_method(c_tun_interface, "querySocketUid",
                                                   "(ILjava/lang/String;Ljava/lang/String;)I");
    m_tun_interface_verified_app_owner_uid = find_method(c_tun_interface, "verifiedAppOwnerUid",
            "(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I");
    m_completable_complete = find_method(c_completable, "complete",
                                         "(Ljava/lang/Object;)Z");
    m_fetch_callback_report = find_method(c_fetch_callback, "report",
                                          "(Ljava/lang/String;)V");
    m_fetch_callback_complete = find_method(c_fetch_callback, "complete",
                                            "(Ljava/lang/String;)V");
    m_completable_complete_exceptionally = find_method(c_completable, "completeExceptionally",
                                                       "(Ljava/lang/Throwable;)Z");
    m_logcat_interface_received = find_method(c_logcat_interface, "received",
                                              "(Ljava/lang/String;)I");
    m_clash_exception = find_method(_c_clash_exception, "<init>",
                                    "(Ljava/lang/String;)V");
    m_get_message = find_method(c_throwable, "getMessage",
                                "()Ljava/lang/String;");
    m_open = (*env)->GetStaticMethodID(env, _c_content, "open",
                                       "(Ljava/lang/String;)I");

    o_unit = (*env)->GetStaticObjectField(env, c_unit,
                                          (*env)->GetStaticFieldID(env, c_unit, "INSTANCE",
                                                                   "Lkotlin/Unit;"));

    c_clash_exception = (jclass) new_global(_c_clash_exception);
    c_content = (jclass) new_global(_c_content);
    o_unit = new_global(o_unit);

    bind_node_probe_socket_func = &call_node_probe_bind_socket_impl;
    mark_socket_func = &call_tun_interface_mark_socket_impl;
    query_socket_uid_func = &call_tun_interface_query_socket_uid_impl;
    verified_app_owner_uid_func = &call_tun_interface_verified_app_owner_uid_impl;
    complete_func = &call_completable_complete_impl;
    fetch_report_func = &call_fetch_callback_report_impl;
    fetch_complete_func = &call_fetch_callback_complete_impl;
    logcat_received_func = &call_logcat_interface_received_impl;
    open_content_func = &open_content_impl;
    release_object_func = &release_jni_object_impl;

    return JNI_VERSION_1_6;
}

JNIEXPORT jstring JNICALL
Java_com_github_kr328_clash_core_bridge_Bridge_nativeCoreVersion(JNIEnv *env, jobject thiz) {
    TRACE_METHOD();
    
    char* Version = make_String(GIT_VERSION);

    return new_string(Version);
}