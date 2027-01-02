// Starts Ferrix where it is no program of its own but a part of an app. The
// rest is the library that Rust makes of `crates/ferrix-app`.

extern "C" int ferrix_main();

int main(int, char **)
{
    return ferrix_main();
}

#ifdef __ANDROID__
#include <jni.h>

extern "C" jint ferrix_loaded(JavaVM *vm);

extern "C" JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *)
{
    return ferrix_loaded(vm);
}
#endif
