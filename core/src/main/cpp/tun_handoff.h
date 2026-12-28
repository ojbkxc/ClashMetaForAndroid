#pragma once

#include <fcntl.h>

// Called synchronously with a descriptor borrowed from an open Java PFD.
// jni_helper.h and the Go startTun declaration are provided by the caller.
static jint start_borrowed_tun(JNIEnv *env, jint fd, jstring stack, jstring gateway,
                               jstring portal, jstring dns, jobject cb) {
    // All TUN arguments are generated ASCII stack names and IP literals.
    // Acquire JNI resources before obtaining the native-owned descriptor; if
    // JNI throws, preserve the pending exception for Java's PFD.use cleanup.
    const char *_stack = NULL, *_gateway = NULL, *_portal = NULL, *_dns = NULL;
    jobject _interface = NULL;
    jint result = 1;

    if (fd < 0 || stack == NULL || gateway == NULL || portal == NULL ||
        dns == NULL || cb == NULL) goto cleanup;
    _stack = (*env)->GetStringUTFChars(env, stack, NULL);
    if (_stack == NULL || (*env)->ExceptionCheck(env)) goto cleanup;
    _gateway = (*env)->GetStringUTFChars(env, gateway, NULL);
    if (_gateway == NULL || (*env)->ExceptionCheck(env)) goto cleanup;
    _portal = (*env)->GetStringUTFChars(env, portal, NULL);
    if (_portal == NULL || (*env)->ExceptionCheck(env)) goto cleanup;
    _dns = (*env)->GetStringUTFChars(env, dns, NULL);
    if (_dns == NULL || (*env)->ExceptionCheck(env)) goto cleanup;
    _interface = new_global(cb);
    if (_interface == NULL || (*env)->ExceptionCheck(env)) goto cleanup;

    // fd remains borrowed from ParcelFileDescriptor; never close it here.
    // A positive duplicate also avoids upstream's fd=0 "create TUN" sentinel.
    int owned_fd = fcntl(fd, F_DUPFD_CLOEXEC, 3);
    if (owned_fd < 0) goto cleanup;

    // Ownership of both the duplicate and callback is transferred to Go.
    // Do not close a potentially consumed/reused descriptor after startTun.
    result = startTun(owned_fd, _stack, _gateway, _portal, _dns, _interface);
    _interface = NULL;

cleanup:
    if (_interface != NULL) del_global(_interface);
    if (_dns != NULL) (*env)->ReleaseStringUTFChars(env, dns, _dns);
    if (_portal != NULL) (*env)->ReleaseStringUTFChars(env, portal, _portal);
    if (_gateway != NULL) (*env)->ReleaseStringUTFChars(env, gateway, _gateway);
    if (_stack != NULL) (*env)->ReleaseStringUTFChars(env, stack, _stack);
    return result;
}
