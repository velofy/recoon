// The door between the Android app and the engine in core/. Engine.java is the other side.
#include <jni.h>
#include <stdlib.h>
#include "recoon_core.h"

#define ENGINE(e) ((RecoonEngine *)(intptr_t)(e))
#define DOOR(type, name) JNIEXPORT type JNICALL Java_co_velofy_recoon_Engine_##name

DOOR(jlong, open)(JNIEnv *env, jclass c) { return (jlong)(intptr_t)recoon_new(); }
DOOR(void, free)(JNIEnv *env, jclass c, jlong e) { recoon_free(ENGINE(e)); }
DOOR(void, begin)(JNIEnv *env, jclass c, jlong e, jlong t) { recoon_begin(ENGINE(e), (uint64_t)t); }
DOOR(void, pause)(JNIEnv *env, jclass c, jlong e, jlong t) { recoon_pause(ENGINE(e), (uint64_t)t); }
DOOR(void, resume)(JNIEnv *env, jclass c, jlong e, jlong t) { recoon_resume(ENGINE(e), (uint64_t)t); }
DOOR(jlong, elapsed)(JNIEnv *env, jclass c, jlong e, jlong t) { return (jlong)recoon_elapsed(ENGINE(e), (uint64_t)t); }
DOOR(jlong, position)(JNIEnv *env, jclass c, jlong e) { return (jlong)recoon_position(ENGINE(e)); }
DOOR(jlong, bits)(JNIEnv *env, jclass c, jint width, jint height, jint fps) {
  return (jlong)recoon_plan((uint32_t)width, (uint32_t)height, (uint32_t)fps).bits_per_second;
}

// -1 when the moment is not in the video.
DOOR(jlong, map)(JNIEnv *env, jclass c, jlong e, jlong t) {
  uint64_t out;
  return recoon_map(ENGINE(e), (uint64_t)t, &out) ? (jlong)out : -1;
}

DOOR(void, add)(JNIEnv *env, jclass c, jlong e, jint source, jfloatArray samples, jint count, jlong at) {
  if (count < 0 || count > (*env)->GetArrayLength(env, samples)) return;
  jfloat *s = (*env)->GetFloatArrayElements(env, samples, NULL);
  if (!s) return;
  recoon_add(ENGINE(e), (size_t)source, s, (size_t)count, (uint64_t)at);
  (*env)->ReleaseFloatArrayElements(env, samples, s, JNI_ABORT);
}

DOOR(jint, take)(JNIEnv *env, jclass c, jlong e, jlong frame, jfloatArray out) {
  jsize room = (*env)->GetArrayLength(env, out);
  jfloat *o = (*env)->GetFloatArrayElements(env, out, NULL);
  if (!o) return 0;
  size_t taken = recoon_take(ENGINE(e), (uint64_t)frame, o, (size_t)room);
  (*env)->ReleaseFloatArrayElements(env, out, o, 0);
  return (jint)taken;
}
