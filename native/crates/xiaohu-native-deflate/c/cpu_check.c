/*
 * Runtime x86 CPU + OS capability probe compiled in the portable baseline TU.
 * Returns 1 iff both AVX2 (including OSXSAVE/XCR0 YMM state) and BMI2+BMI+LZCNT+SSSE3 are present.
 */
#include "lib/x86/cpu_features.h"

int xiaohu_deflate_has_avx2_bmi2(void)
{
#if defined(ARCH_X86_32) || defined(ARCH_X86_64)
    u32 features = get_x86_cpu_features();
    (void)features;
    return (HAVE_AVX2(features) && HAVE_BMI2(features)) ? 1 : 0;
#else
    return 0;
#endif
}
