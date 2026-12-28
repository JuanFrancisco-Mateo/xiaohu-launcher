//! The assembler and the validator of the `dxcompiler.dll` beside `dxc.exe`: `dxc` itself takes no
//! listing. Only what `wide_loads` needs, by hand (`dxcapi.h`): a build script pulls in no bindings.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_LIBRARY: Guid = Guid(0x6245_d6af, 0x66e0, 0x48fd, [0x80, 0xb4, 0x4d, 0x27, 0x17, 0x96, 0x74, 0x8c]);
const IID_LIBRARY: Guid = Guid(0xe520_4dc7, 0xd18c, 0x4c3c, [0xbd, 0xfb, 0x85, 0x16, 0x73, 0x98, 0x0f, 0xe7]);
const CLSID_ASSEMBLER: Guid = Guid(0xd728_db68, 0xf903, 0x4f80, [0x94, 0xcd, 0xdc, 0xcf, 0x76, 0xec, 0x71, 0x51]);
const IID_ASSEMBLER: Guid = Guid(0x091f_7a26, 0x1c1f, 0x4948, [0x90, 0x4b, 0xe6, 0xe3, 0xa8, 0xa7, 0x71, 0xd5]);
const CLSID_VALIDATOR: Guid = Guid(0x8ca3_e215, 0xf728, 0x4cf3, [0x8c, 0xdd, 0x88, 0xaf, 0x91, 0x75, 0x87, 0xa1]);
const IID_VALIDATOR: Guid = Guid(0xa6e8_2bd2, 0x1fd7, 0x4826, [0x98, 0x11, 0x28, 0x57, 0xe7, 0x97, 0xf4, 0x9a]);
/// `DxcValidatorFlags_InPlaceEdit`: the digest is written into the container validated.
const IN_PLACE: u32 = 1;

type Hresult = i32;
type CreateInstance = unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut c_void) -> Hresult;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

/// An interface pointer, let go when dropped.
struct Com(*mut c_void);

impl Com {
    /// The method at `slot` of the interface's table.
    ///
    /// # Safety
    /// `F` is that method's type.
    unsafe fn method<F: Copy>(&self, slot: usize) -> F {
        assert_eq!(size_of::<F>(), size_of::<*const c_void>());
        // SAFETY: an interface pointer points at its table of methods; the caller answers for `F`.
        unsafe { (*self.0.cast::<*const *const c_void>()).add(slot).cast::<F>().read() }
    }

    /// The bytes of an `IDxcBlob`.
    fn bytes(&self) -> &[u8] {
        // SAFETY: `GetBufferPointer` and `GetBufferSize`, which stay as they are while the blob lives.
        unsafe {
            let pointer = self.method::<unsafe extern "system" fn(*mut c_void) -> *const u8>(3)(self.0);
            let size = self.method::<unsafe extern "system" fn(*mut c_void) -> usize>(4)(self.0);
            if pointer.is_null() || size == 0 { &[] } else { std::slice::from_raw_parts(pointer, size) }
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `IUnknown::Release` of the one reference held.
        unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}

/// What a call that hands out an interface gave.
fn handed(what: &str, hr: Hresult, pointer: *mut c_void) -> Result<Com, String> {
    if hr < 0 || pointer.is_null() { Err(format!("{what}: {hr:#010x}")) } else { Ok(Com(pointer)) }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// One of each, for the thread that made it.
pub struct Assembler {
    library: Com,
    assembler: Com,
    validator: Com,
}

impl Assembler {
    /// Of the `dxcompiler.dll` at `dll`, which stays loaded.
    pub fn open(dll: &Path) -> Result<Self, String> {
        // SAFETY: a null-terminated path and name; the function is of the type `dxcapi.h` gives it.
        let create: CreateInstance = unsafe {
            let module = LoadLibraryW(wide(dll).as_ptr());
            if module.is_null() {
                return Err(format!("{} does not load", dll.display()));
            }
            let found = GetProcAddress(module, c"DxcCreateInstance".as_ptr().cast());
            if found.is_null() {
                return Err(format!("{} has no DxcCreateInstance", dll.display()));
            }
            std::mem::transmute::<*mut c_void, CreateInstance>(found)
        };
        let make = |class: &Guid, interface: &Guid, what: &str| {
            let mut made = null_mut();
            // SAFETY: two ids and a place for the pointer.
            let hr = unsafe { create(class, interface, &mut made) };
            handed(what, hr, made)
        };
        Ok(Self {
            library: make(&CLSID_LIBRARY, &IID_LIBRARY, "IDxcLibrary")?,
            assembler: make(&CLSID_ASSEMBLER, &IID_ASSEMBLER, "IDxcAssembler")?,
            validator: make(&CLSID_VALIDATOR, &IID_VALIDATOR, "IDxcValidator")?,
        })
    }

    /// The validated container of the listing in file `listing`.
    pub fn assemble(&self, listing: &Path) -> Result<Vec<u8>, String> {
        type FromFile = unsafe extern "system" fn(*mut c_void, *const u16, *mut u32, *mut *mut c_void) -> Hresult;
        type Assemble = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> Hresult;
        type Validate = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut *mut c_void) -> Hresult;
        let mut made = null_mut();
        // SAFETY: `IDxcLibrary::CreateBlobFromFile`, the code page left to it.
        let hr = unsafe { self.library.method::<FromFile>(5)(self.library.0, wide(listing).as_ptr(), null_mut(), &mut made) };
        let text = handed("CreateBlobFromFile", hr, made)?;
        let mut made = null_mut();
        // SAFETY: `IDxcAssembler::AssembleToContainer`.
        let hr = unsafe { self.assembler.method::<Assemble>(3)(self.assembler.0, text.0, &mut made) };
        let container = succeeded("assembling", handed("AssembleToContainer", hr, made)?)?.ok_or("assembling gave nothing")?;
        let mut made = null_mut();
        // SAFETY: `IDxcValidator::Validate`.
        let hr = unsafe { self.validator.method::<Validate>(3)(self.validator.0, container.0, IN_PLACE, &mut made) };
        succeeded("validating", handed("Validate", hr, made)?)?;
        Ok(container.bytes().to_vec())
    }
}

/// The result of an `IDxcOperationResult`, or what it says went wrong.
fn succeeded(what: &str, operation: Com) -> Result<Option<Com>, String> {
    type Out = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult;
    type Status = unsafe extern "system" fn(*mut c_void, *mut Hresult) -> Hresult;
    let out = |slot: usize| {
        let mut made = null_mut();
        // SAFETY: `GetResult` (4) and `GetErrorBuffer` (5) hand out a blob or null.
        let hr = unsafe { operation.method::<Out>(slot)(operation.0, &mut made) };
        (hr >= 0 && !made.is_null()).then(|| Com(made))
    };
    let mut status = -1;
    // SAFETY: `GetStatus`.
    let hr = unsafe { operation.method::<Status>(3)(operation.0, &mut status) };
    if hr < 0 || status < 0 {
        let said = out(5).map(|e| String::from_utf8_lossy(e.bytes()).into_owned()).unwrap_or_default();
        return Err(format!("{what} failed ({status:#010x}): {}", said.trim_end_matches('\0').trim()));
    }
    Ok(out(4))
}
