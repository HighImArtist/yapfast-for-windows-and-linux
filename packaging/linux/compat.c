/* glibc 2.43 gave these libm functions new symbol versions. Binding the old
 * ones lets the release also run on glibc 2.39, such as Ubuntu 24.04.
 * Linked with -Wl,--wrap for each. */
#define OLD(name) __asm__(".symver old_" #name ", " #name "@GLIBC_2.2.5")
#define ONE(name)                                                    \
    extern float old_##name(float); OLD(name);                       \
    float __wrap_##name(float x) { return old_##name(x); }
ONE(acosf) ONE(acoshf) ONE(asinf) ONE(coshf) ONE(sinhf) ONE(log10f)
extern float old_atan2f(float, float); OLD(atan2f);
float __wrap_atan2f(float y, float x) { return old_atan2f(y, x); }
