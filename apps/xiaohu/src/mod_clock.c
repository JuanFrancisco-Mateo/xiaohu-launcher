#include <intrin.h>
#include <stdint.h>
extern int32_t xiaohu_mod_clock_from(uint32_t, float, uintptr_t);
extern int32_t xiaohu_mod_scene_enter_from(uint64_t, uint32_t, uint64_t *, uintptr_t);
/* Capture the immediate ABI caller, including calls made on a DLL worker. */
__declspec(noinline) int32_t xiaohu_mod_clock(uint32_t mode, float value) {
    return xiaohu_mod_clock_from(mode, value, (uintptr_t)_ReturnAddress());
}
__declspec(noinline) int32_t xiaohu_mod_scene_enter(uint64_t expected_epoch, uint32_t theatre_flags, uint64_t *out_lease_id) {
    return xiaohu_mod_scene_enter_from(expected_epoch, theatre_flags, out_lease_id, (uintptr_t)_ReturnAddress());
}
