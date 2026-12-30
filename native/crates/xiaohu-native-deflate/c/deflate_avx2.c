/*
 * AVX2 + BMI2 translation unit for libdeflate's DEFLATE/zlib decompressor.
 *
 * Compiled separately with /arch:AVX2 (MSVC) or -mavx2 -mbmi2 -mbmi -mlzcnt -mssse3
 * (GCC/Clang) so compiler-generated shifts, table builds, and match copies use BMI2
 * and VEX instructions while the baseline TU remains safe on all x86-64 CPUs.
 *
 * Callers must check xiaohu_deflate_has_avx2_bmi2() before entering this TU.
 */
#include "lib/lib_common.h"

#define libdeflate_deflate_decompress_ex  xiaohu_deflate_decompress_avx2_ex
#define libdeflate_deflate_decompress     xiaohu_deflate_decompress_avx2
#define libdeflate_alloc_decompressor_ex  xiaohu_alloc_decompressor_avx2_ex
#define libdeflate_alloc_decompressor     xiaohu_alloc_decompressor_avx2
#define libdeflate_free_decompressor      xiaohu_free_decompressor_avx2
#define libdeflate_zlib_decompress_ex     xiaohu_zlib_decompress_avx2_ex
#define libdeflate_zlib_decompress        xiaohu_zlib_decompress_avx2

#include "lib/deflate_decompress.c"
#include "lib/zlib_decompress.c"
