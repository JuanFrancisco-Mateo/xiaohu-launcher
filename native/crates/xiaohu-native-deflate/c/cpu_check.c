/*
 * Runtime x86 CPU + OS capability probe compiled in the portable baseline TU.
 *
 * Returns 1 iff every ISA feature that the `/arch:AVX2` (MSVC) or
 * `-mavx2 -mbmi2 -mbmi -mlzcnt -mssse3` (GCC/Clang) translation unit may emit
 * is supported by both CPU and OS:
 *   - AVX + OSXSAVE/XCR0 YMM state + AVX2 (libdeflate's probe)
 *   - BMI + BMI2 + LZCNT + SSSE3 + SSE3 + SSE2 (libdeflate's probe)
 *   - FMA, SSE4.1, SSE4.2, MOVBE, POPCNT (MSVC `/arch:AVX2` may emit `movbe`
 *     for byte swaps and SSE4.2/FMA/POPCNT instructions)
 *   - On hybrid x86 CPUs (CPUID leaf 7.0 EDX bit 15) on Windows, also checks
 *     the OS all-core intersection `PF_AVX2_INSTRUCTIONS_AVAILABLE` so a probe
 *     on a P-core cannot enable AVX2 if another core lacks it.
 */
#include "lib/x86/cpu_features.h"

#if defined(ARCH_X86_32) || defined(ARCH_X86_64)
#ifdef _WIN32
#ifndef PF_AVX2_INSTRUCTIONS_AVAILABLE
#define PF_AVX2_INSTRUCTIONS_AVAILABLE 40U
#endif
extern __declspec(dllimport) int __stdcall IsProcessorFeaturePresent(unsigned long feature);
#endif

static inline void
xiaohu_cpuid(u32 leaf, u32 subleaf, u32 *a, u32 *b, u32 *c, u32 *d)
{
#ifdef _MSC_VER
	int result[4];

	__cpuidex(result, (int)leaf, (int)subleaf);
	*a = (u32)result[0];
	*b = (u32)result[1];
	*c = (u32)result[2];
	*d = (u32)result[3];
#else
	__asm__ volatile("cpuid"
			 : "=a" (*a), "=b" (*b), "=c" (*c), "=d" (*d)
			 : "a" (leaf), "c" (subleaf));
#endif
}
#endif

int xiaohu_deflate_has_avx2_bmi2(void)
{
#if defined(ARCH_X86_32) || defined(ARCH_X86_64)
	u32 features = get_x86_cpu_features();
	u32 max_leaf, a, b, c, d;
	const u32 leaf1_ecx_required =
		(1U << 12) | /* FMA */
		(1U << 19) | /* SSE4.1 */
		(1U << 20) | /* SSE4.2 */
		(1U << 22) | /* MOVBE */
		(1U << 23) | /* POPCNT */
		(1U << 27) | /* OSXSAVE */
		(1U << 28);  /* AVX */

	if (!HAVE_AVX(features) || !HAVE_AVX2(features) || !HAVE_BMI2(features))
		return 0;

	xiaohu_cpuid(0, 0, &max_leaf, &b, &c, &d);
	if (max_leaf < 7)
		return 0;

	xiaohu_cpuid(1, 0, &a, &b, &c, &d);
	if ((c & leaf1_ecx_required) != leaf1_ecx_required)
		return 0;

	xiaohu_cpuid(7, 0, &a, &b, &c, &d);
	if ((d & (1U << 15)) != 0) {
#ifdef _WIN32
		if (!IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE))
			return 0;
#endif
	}
	return 1;
#else
	return 0;
#endif
}
