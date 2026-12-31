// SPDX-License-Identifier: GPL-3.0-or-later
// Second safety net around GTA VI script-native invocations from mods.
// Never replaces the host readiness gate or script_call VM context in mod_api.rs:
// records fault address, access type, and faulting RIP so mod_api can log once
// and permanently refuse that native for the rest of the session.

typedef struct {
    unsigned int code;
    unsigned int access_type;
    unsigned long long rip;
    unsigned long long fault_addr;
} xiaohu_seh_fault_t;

typedef struct {
    unsigned int ExceptionCode;
    unsigned int ExceptionFlags;
    void* ExceptionRecord;
    void* ExceptionAddress;
    unsigned int NumberParameters;
    unsigned int _pad;
    unsigned long long ExceptionInformation[15];
} xiaohu_exception_record_t;

typedef struct {
    xiaohu_exception_record_t* ExceptionRecord;
    void* ContextRecord;
} xiaohu_exception_pointers_t;

void* __cdecl _exception_info(void);
unsigned long __cdecl _exception_code(void);

static int xiaohu_seh_filter(void* ep_raw, xiaohu_seh_fault_t* out) {
    if (out) {
        out->code = 0;
        out->access_type = 0xFFFFFFFFu;
        out->rip = 0;
        out->fault_addr = 0;
        xiaohu_exception_pointers_t* ep = (xiaohu_exception_pointers_t*)ep_raw;
        if (ep && ep->ExceptionRecord) {
            xiaohu_exception_record_t* rec = ep->ExceptionRecord;
            out->code = rec->ExceptionCode;
            out->rip = (unsigned long long)(unsigned long long*)rec->ExceptionAddress;
            if (rec->NumberParameters >= 2) {
                out->access_type = (unsigned int)rec->ExceptionInformation[0];
                out->fault_addr = rec->ExceptionInformation[1];
            }
        }
    }
    return 1; /* EXCEPTION_EXECUTE_HANDLER */
}

typedef void (__cdecl *xiaohu_native_handler_t)(void* vm_ctx);

int xiaohu_native_invoke_seh(xiaohu_native_handler_t fn, void* vm_ctx, xiaohu_seh_fault_t* out) {
    __try {
        fn(vm_ctx);
        return 0;
    } __except (xiaohu_seh_filter(_exception_info(), out)) {
        if (out && out->code == 0) {
            out->code = (unsigned int)_exception_code();
        }
        return -4;
    }
}
