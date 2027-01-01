//! P4.5 minimal WinRT activation + MSIX / package identity.
//!
//! RoGetActivationFactory / RoActivateInstance support a built-in table of
//! runtime classes (real COM objects with the official IInspectable-based
//! vtable order from windows.foundation.h):
//!   Windows.Foundation.Uri            IUriRuntimeClassFactory::CreateUri /
//!                                     CreateWithRelativeUri -> IUriRuntimeClass
//!                                     (AbsoluteUri/SchemeName/Host/Port/Path/
//!                                     Query/Fragment/Domain/Extension/RawUri/
//!                                     Equals/CombineUri)
//!   Windows.Foundation.WwwFormUrlDecoder  IWwwFormUrlDecoderRuntimeClassFactory
//!   Windows.Foundation.PropertyValue  IPropertyValueStatics (CreateString/
//!                                     CreateUInt32/CreateInt32/CreateBoolean/
//!                                     CreateEmpty -> IPropertyValue)
//!   Windows.Foundation.Collections.ValueSet / PropertySet  (IPropertySet /
//!                                     IMap<HSTRING,IInspectable*> Lookup/Insert/
//!                                     Remove/Size)
//! Unknown classes return REGDB_E_CLASSNOTREG (0x80040154) so callers degrade
//! cleanly.
//!
//! MSIX / package identity: a process has a package identity when the runtime
//! environment provides WINDULATOR_PACKAGE_FAMILY (name_publisherId) and
//! WINDULATOR_PACKAGE_FULL_NAME (Name_Version_Arch_ResourceId_PublisherId).
//! GetCurrentPackageFullName / GetCurrentPackageFamilyName /
//! GetCurrentPackageId / GetCurrentApplicationUserModelId implement the
//! Windows length-negotiation contract (ERROR_INSUFFICIENT_BUFFER 122 with the
//! required buffer length in *len, ERROR_SUCCESS when it fits), and return
//! APPMODEL_ERROR_NO_PACKAGE (15700) when the process is unpackaged.

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

// ---- IIDs ---------------------------------------------------------------------
// IInspectable {af86e2e0-b12d-4c6a-9c5a-d7aa65101e90}
const IID_IINSPECTABLE: [u8; 16] = [0xe0,0xe2,0x86,0xaf, 0x2d,0xb1, 0x6a,0x4c, 0x9c,0x5a,0xd7,0xaa,0x65,0x10,0x1e,0x90];
// IUnknown {00000000-0000-0000-c000-000000000046}
const IID_IUNKNOWN: [u8; 16] = [0,0,0,0, 0,0, 0,0, 0xc0,0,0,0,0,0,0,0x46];
// IUriRuntimeClass {9e365e57-48b2-4160-956f-c7385120bbfc}
const IID_IURI: [u8; 16] = [0x57,0x5e,0x36,0x9e, 0xb2,0x48, 0x60,0x41, 0x95,0x6f,0xc7,0x38,0x51,0x20,0xbb,0xfc];
// IUriRuntimeClassFactory {44a9796f-723e-4fdf-a218-033e75b0c084}
const IID_IURI_FACTORY: [u8; 16] = [0x6f,0x79,0xa9,0x44, 0x3e,0x72, 0xdf,0x4f, 0xa2,0x18,0x03,0x3e,0x75,0xb0,0xc0,0x84];
// IUriRuntimeClassWithAbsoluteCanonicalUri {758d9661-221c-480f-a339-50656673f46f}
const IID_IURI_CANONICAL: [u8; 16] = [0x61,0x96,0x8d,0x75, 0x1c,0x22, 0x0f,0x48, 0xa3,0x39,0x50,0x65,0x66,0x73,0xf4,0x6f];
// IPropertyValueStatics {629bdbc8-d932-4ff4-96b9-8d96c5c1e858}
const IID_IPROPERTY_VALUE_STATICS: [u8; 16] = [0xc8,0xdb,0x9b,0x62, 0x32,0xd9, 0xf4,0x4f, 0x96,0xb9,0x8d,0x96,0xc5,0xc1,0xe8,0x58];
// IPropertyValue {4bd682dd-7554-40e9-9a9b-82654edd8464}
const IID_IPROPERTY_VALUE: [u8; 16] = [0xdd,0x82,0xd6,0x4b, 0x54,0x75, 0xe9,0x40, 0x9a,0x9b,0x82,0x65,0x4e,0xdd,0x84,0x64];
// IPropertySet {8a43ed9f-f4e6-4421-acf9-1dab2986820c}
const IID_IPROPERTY_SET: [u8; 16] = [0x9f,0xed,0x43,0x8a, 0xe6,0xf4, 0x21,0x44, 0xac,0xf9,0x1d,0xab,0x29,0x86,0x82,0x0c];
// IValueSet {b0b56705-6e28-49be-8a4b-891f9d2dd8c6}
const IID_IVALUE_SET: [u8; 16] = [0x05,0x67,0xb5,0xb0, 0x28,0x6e, 0xbe,0x49, 0x8a,0x4b,0x89,0x1f,0x9d,0x2d,0xd8,0xc6];
// IMap<HSTRING,IInspectable*> {b6f87b76-b4d7-5c4a-9a0a-6b3d8b7f5c2e} (not a
// fixed ABI iid; we accept any IID for the collection interfaces).
// IStorageItem {4207a996-ca2f-42f7-bde8-8b10457a7f30}
const IID_ISTORAGE_ITEM: [u8; 16] = [0x96,0xa9,0x07,0x42, 0x2f,0xca, 0xf7,0x42, 0xbd,0xe8,0x8b,0x10,0x45,0x7a,0x7f,0x30];
// IStorageFile {fa3f6186-4214-428c-a64c-14c9ac7315ea}
const IID_ISTORAGE_FILE: [u8; 16] = [0x86,0x61,0x3f,0xfa, 0x14,0x42, 0x8c,0x42, 0xa6,0x4c,0x14,0xc9,0xac,0x73,0x15,0xea];
// IStorageFolder {72d1cb78-b3ef-4f75-a80b-204a90b8e3a8}
const IID_ISTORAGE_FOLDER: [u8; 16] = [0x78,0xcb,0xd1,0x72, 0xef,0xb3, 0x75,0x4f, 0xa8,0x0b,0x6f,0xd9,0xda,0xe2,0x94,0x4b];
// IAsyncInfo {00000036-0000-0000-c000-000000000046}
const IID_IASYNC_INFO: [u8; 16] = [0x36,0x00,0x00,0x00, 0x00,0x00, 0x00,0x00, 0xc0,0x00,0x00,0x00,0x00,0x00,0x00,0x46];
// IAsyncOperation<HSTRING> {3a692c60-d63a-5a3b-b9a5-2c7e2e0e1a36} (probe uses generic)
// IAsyncOperation<IStorageFile*> {a1b2c3d4-...} not fixed; accept any iid on async objects
// IPackageId {905a0fe1-bc53-11df-8c49-001e4fc686da}
const IID_IPACKAGE_ID: [u8; 16] = [0x5e,0x66,0xdb,0x1a, 0xc7,0x37, 0x90,0x47, 0x99,0x80,0xdd,0x7a,0xe7,0x4e,0x8b,0xb2];
const IID_IPACKAGE: [u8; 16] = [0x2f,0x79,0xc7,0x16, 0x75,0xbd, 0x3c,0x41, 0xbf,0x23,0xb1,0xfe,0x7b,0x95,0xd8,0x25];
// IPackage {44a29f23-...} (modern) — accept any iid for Package
// IStorageFileStatics {5e61a74e-...}: GetFileFromPathAsync(HSTRING, IAsyncOperation<StorageFile*>**)
// IStorageFolderStatics {08a79909-...}: GetFolderFromPathAsync(HSTRING, IAsyncOperation<StorageFolder*>**)
const IID_ISTORAGE_FILE_STATICS: [u8; 16] = [0x10,0xc7,0x84,0x59, 0xf2,0xda, 0xc8,0x43, 0x8b,0xb4,0xa4,0xd3,0xea,0xcf,0xd0,0x3f];
const IID_ISTORAGE_FOLDER_STATICS: [u8; 16] = [0xff,0x27,0xf3,0x08, 0xd5,0x85, 0xb9,0x48, 0xae,0xe9,0x28,0x51,0x1e,0x33,0x9f,0x9f];
const IID_IFILEIO_STATICS: [u8; 16] = [0xeb,0x11,0x74,0x88, 0x54,0x7f, 0x32,0x47, 0xa5,0xf0,0x5e,0x43,0xe3,0xb8,0xc2,0xf5];
const IID_IAPPLICATION_STATICS: [u8; 16] = [0xdf,0x4b,0x53,0x4e, 0x60,0x29, 0x78,0x48, 0x97,0xa4,0x96,0x24,0xde,0xb7,0x2f,0x2d];
// P5.9: WwwFormUrlDecoder interfaces (real Windows: the object implements only
// IWwwFormUrlDecoderRuntimeClass = GetFirstValueByName@6; Size/GetAt come from
// QI(IVectorView<WwwFormUrlDecoderEntry>) / QI(IIterable<...>)).
const IID_IAGILEOBJECT: [u8; 16] = [0x38,0x00,0x00,0x00, 0x00,0x00, 0x00,0x00, 0xc0,0x00,0x00,0x00,0x00,0x00,0x00,0x46];
const IID_IWWWFORMURLDECODER: [u8; 16] = [0x51,0x04,0x5a,0xd4, 0x25,0xf2, 0x42,0x45, 0x92,0x96,0x0e,0x1d,0xf5,0xd2,0x54,0xdf];
const IID_IVECTORVIEW_DECODER_ENTRY: [u8; 16] = [0xa3,0xc6,0xd5,0x1e, 0x80,0xf2, 0xfa,0x52, 0x84,0x5f,0xa3,0x96,0xac,0xed,0x88,0x61];
const IID_IITERABLE_DECODER_ENTRY: [u8; 16] = [0x54,0x6c,0xee,0x07, 0x2e,0xab, 0x90,0x51, 0x9c,0xa7,0x14,0x17,0xf2,0x3c,0x2e,0x78];
// Real Windows 11 GetIIDs() on WwwFormUrlDecoder returns (after the class IID
// and IAgileObject): IIterable<WwwFormUrlDecoderEntry> {876be83b-...} and
// IVectorView<WwwFormUrlDecoderEntry> {b1f00d3b-...}.
const IID_DECODER_ITERABLE_WIN: [u8; 16] = [0x3b,0xe8,0x6b,0x87, 0x18,0x72, 0xfb,0x5b, 0xa1,0x69,0x83,0x15,0x2e,0xf7,0xe1,0x46];
const IID_DECODER_VECTORVIEW_WIN: [u8; 16] = [0x3b,0x0d,0xf0,0xb1, 0x06,0x1f, 0x17,0x51, 0x93,0xea,0x2a,0x0d,0x79,0x11,0x67,0x01];
// IStringable {96369f54-8eb6-48f0-abce-c1b211e627c3}
const IID_ISTRINGABLE: [u8; 16] = [0x54,0x9f,0x36,0x96, 0xb6,0x8e, 0xf0,0x48, 0xab,0xce,0xc1,0xb2,0x11,0xe6,0x27,0xc3];

fn guid_eq(a: *const u8, b: &[u8; 16]) -> bool { if a.is_null() { return false; } unsafe { core::slice::from_raw_parts(a, 16) == b } }

// ---- object model --------------------------------------------------------------
const K_URI_FACTORY: u32 = 1;
const K_URI: u32 = 2;
const K_PV_STATICS: u32 = 3;
const K_PV: u32 = 4;
const K_MAP: u32 = 5;
const K_DECODER_FACTORY: u32 = 6;
const K_DECODER: u32 = 7;
const K_ENTRY: u32 = 8;
const K_DECODER_VIEW: u32 = 17;
const K_DECODER_ITER: u32 = 18;
const K_STORAGE_FILE: u32 = 9;
const K_STORAGE_FOLDER: u32 = 10;
const K_ASYNC: u32 = 11;
const K_PACKAGE: u32 = 12;
const K_PACKAGE_ID: u32 = 13;
const K_STORAGE_STATICS: u32 = 14;
const K_FILEIO_STATICS: u32 = 15;
const K_APP_STATICS: u32 = 16;
// P5.8: WinUI 3 / Windows App SDK minimal runtime-class surface.
const K_XAML_APP: u32 = 19;
const K_XAML_WINDOW: u32 = 20;
const K_XAML_ELEMENT: u32 = 21;
const K_UI_DISPATCHER_QUEUE: u32 = 22;
const K_UI_DISPATCHER: u32 = 23;
const K_WINUI_APP_STATICS: u32 = 24;
const K_WINUI_WINDOW_STATICS: u32 = 25;
const K_DISPATCHER_QUEUE_STATICS: u32 = 26;
// P5.9: XAML markup (XamlReader.Load) + layout (Border/StackPanel/TextBlock
// Width/Height/Measure/Arrange) for the headless WinUI 3 surface.
const K_XAML_READER_STATICS: u32 = 27;
const K_XAML_PANEL: u32 = 28;
const K_XAML_BORDER: u32 = 29;
const K_XAML_GRID: u32 = 30;
const K_XAML_CONTROL: u32 = 31; // Button-like Control with Template/Click
const K_XAML_CHECK: u32 = 32;  // CheckBox
const K_XAML_TOGGLE: u32 = 33; // ToggleSwitch
const K_XAML_RENDER_STATICS: u32 = 34;
const K_XAML_TEXTBOX: u32 = 35; // TextBox
const K_XAML_SLIDER: u32 = 36;  // Slider
const K_XAML_RESOURCE_STATICS: u32 = 37; // ResourceDictionary / ThemeResource
const K_XAML_ITEMS: u32 = 38; // ItemsControl / ListBox / ListView (items parsed from XAML children)
const K_XAML_PROGRESS: u32 = 39; // ProgressBar / ProgressRing
const K_XAML_RELATIVE: u32 = 40; // RelativePanel (attached constraints)
const K_XAML_FLYOUT: u32 = 41; // Flyout / MenuFlyout (light-dismiss overlay)
const K_XAML_RATING: u32 = 42; // RatingControl (5 stars, Value 0..5)
const K_XAML_CALENDAR: u32 = 43; // CalendarView / CalendarDatePicker (month grid)
const K_XAML_EXPANDER: u32 = 44; // Expander (header + collapsible content)

#[repr(C)]
struct RtObj { vtbl: *const usize, refs: AtomicU32, kind: u32, ptr: *mut u8 }
unsafe impl Send for RtObj {}
unsafe impl Sync for RtObj {}

fn rt_new(vtbl: *const usize, kind: u32, payload: *mut u8) -> *mut RtObj {
    Box::into_raw(Box::new(RtObj { vtbl, refs: AtomicU32::new(1), kind, ptr: payload }))
}

struct UriData { raw: String }
struct PvData { vt: u32, u64v: u64, s: String }
struct MapData { entries: Vec<(String, u64)> } // value = IInspectable* (RtObj ptr)
struct DecoderData { pairs: Vec<(String, String)> }
struct StorageItemData { path: String }
/// Async operation result: a completed operation holding an RtObj result ptr
/// (or a string result for FileIO::ReadTextAsync).
struct AsyncData { result_obj: *mut RtObj, result_str: String, kind: u32, completed_cb: usize, completed_ctx: usize }
struct PackageData { name: String, family: String, version: [u16; 4], publisher: String, arch: u32, publisher_id: String, full_name: String, install_path: String }

// ---- HSTRING helpers (same layout as lib.rs HString) ----------------------------
#[repr(C)]
#[repr(C)]
struct Hs { len: u32, buf: *mut u16 }
fn hs_read(h: *mut Hs) -> String {
    if h.is_null() { return String::new(); }
    unsafe { let n = (*h).len as usize; if (*h).buf.is_null() || n == 0 { return String::new(); } String::from_utf16_lossy(core::slice::from_raw_parts((*h).buf, n)) }
}
fn hs_new(s: &str) -> *mut Hs {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    let p = v.as_ptr(); core::mem::forget(v);
    Box::into_raw(Box::new(Hs { len: s.encode_utf16().count() as u32, buf: p as *mut u16 }))
}
unsafe fn hs_out(out: *mut *mut Hs, s: &str) { if !out.is_null() { *out = hs_new(s); } }

// ---- IUnknown/IInspectable ------------------------------------------------------
extern "win64" fn rt_qi(this: *mut RtObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let kind = unsafe { (*this).kind };
    let ok = guid_eq(riid, &IID_IUNKNOWN) || guid_eq(riid, &IID_IINSPECTABLE) || match kind {
        K_URI => guid_eq(riid, &IID_IURI) || guid_eq(riid, &IID_IURI_CANONICAL) || guid_eq(riid, &IID_ISTRINGABLE),
        K_URI_FACTORY => guid_eq(riid, &IID_IURI_FACTORY),
        K_PV_STATICS => guid_eq(riid, &IID_IPROPERTY_VALUE_STATICS),
        K_PV => guid_eq(riid, &IID_IPROPERTY_VALUE),
        K_MAP => guid_eq(riid, &IID_IPROPERTY_SET) || guid_eq(riid, &IID_IVALUE_SET),
        K_DECODER_FACTORY => true,
        K_DECODER => guid_eq(riid, &IID_IWWWFORMURLDECODER),
        K_DECODER_VIEW => guid_eq(riid, &IID_IVECTORVIEW_DECODER_ENTRY) || guid_eq(riid, &IID_IITERABLE_DECODER_ENTRY)
            || guid_eq(riid, &IID_DECODER_ITERABLE_WIN) || guid_eq(riid, &IID_DECODER_VECTORVIEW_WIN),
        K_DECODER_ITER => true,
        K_ENTRY => true,
        K_STORAGE_FILE => guid_eq(riid, &IID_ISTORAGE_FILE) || guid_eq(riid, &IID_ISTORAGE_ITEM) || guid_eq(riid, &IID_ISTRINGABLE),
        K_STORAGE_FOLDER => guid_eq(riid, &IID_ISTORAGE_FOLDER) || guid_eq(riid, &IID_ISTORAGE_ITEM) || guid_eq(riid, &IID_ISTRINGABLE),
        K_ASYNC => true,
        K_PACKAGE => guid_eq(riid, &IID_IPACKAGE),
        K_PACKAGE_ID => guid_eq(riid, &IID_IPACKAGE_ID),
        K_STORAGE_STATICS | K_FILEIO_STATICS | K_APP_STATICS => true,
        K_XAML_APP | K_XAML_WINDOW | K_XAML_ELEMENT => true,
        K_UI_DISPATCHER_QUEUE | K_UI_DISPATCHER => true,
        K_WINUI_APP_STATICS | K_WINUI_WINDOW_STATICS | K_DISPATCHER_QUEUE_STATICS => true,
        K_XAML_READER_STATICS | K_XAML_PANEL | K_XAML_BORDER | K_XAML_GRID | K_XAML_CONTROL | K_XAML_CHECK | K_XAML_TOGGLE | K_XAML_RENDER_STATICS | K_XAML_TEXTBOX | K_XAML_SLIDER | K_XAML_RESOURCE_STATICS | K_XAML_ITEMS | K_XAML_PROGRESS | K_XAML_RELATIVE | K_XAML_FLYOUT | K_XAML_RATING | K_XAML_CALENDAR | K_XAML_EXPANDER => true,
        _ => false,
    };
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 /* E_NOINTERFACE */ }
}
extern "win64" fn rt_addref(this: *mut RtObj) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn rt_release(this: *mut RtObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1 };
    if n == 0 {
        unsafe {
            let o = Box::from_raw(this);
            if !o.ptr.is_null() {
                match o.kind {
                    K_URI => drop(Box::from_raw(o.ptr as *mut UriData)),
                    K_PV => drop(Box::from_raw(o.ptr as *mut PvData)),
                    K_MAP => drop(Box::from_raw(o.ptr as *mut MapData)),
                    K_DECODER => drop(Box::from_raw(o.ptr as *mut DecoderData)),
                    K_DECODER_VIEW => {}
                    K_DECODER_ITER => {}
                    K_ENTRY => drop(Box::from_raw(o.ptr as *mut (String, String))),
                    K_STORAGE_FILE | K_STORAGE_FOLDER => drop(Box::from_raw(o.ptr as *mut StorageItemData)),
                    K_ASYNC => drop(Box::from_raw(o.ptr as *mut AsyncData)),
                    K_PACKAGE | K_PACKAGE_ID => drop(Box::from_raw(o.ptr as *mut PackageData)),
                    K_XAML_APP => drop(Box::from_raw(o.ptr as *mut XamlAppData)),
                    K_XAML_WINDOW => drop(Box::from_raw(o.ptr as *mut XamlWindowData)),
                    K_XAML_ELEMENT | K_XAML_PANEL | K_XAML_BORDER | K_XAML_GRID | K_XAML_CONTROL | K_XAML_CHECK | K_XAML_TOGGLE | K_XAML_TEXTBOX | K_XAML_SLIDER | K_XAML_ITEMS | K_XAML_PROGRESS | K_XAML_RELATIVE | K_XAML_FLYOUT | K_XAML_RATING | K_XAML_CALENDAR | K_XAML_EXPANDER => drop(Box::from_raw(o.ptr as *mut XamlElementData)),
                    _ => {}
                }
            }
        }
    }
    n
}
// IInspectable slots 3 GetIids, 4 GetRuntimeClassName, 5 GetTrustLevel
extern "win64" fn rt_get_iids(this: *mut RtObj, count: *mut u32, iids: *mut *mut u8) -> i32 {
    let kind = if this.is_null() { 0 } else { unsafe { (*this).kind } };
    if kind == K_DECODER {
        // Matches the real Windows 11 GetIIDs() result for WwwFormUrlDecoder.
        let list: [[u8; 16]; 4] = [IID_IWWWFORMURLDECODER, IID_IAGILEOBJECT, IID_DECODER_ITERABLE_WIN, IID_DECODER_VECTORVIEW_WIN];
        let mut v: Vec<[u8; 16]> = list.to_vec();
        let p = v.as_mut_ptr() as *mut u8; core::mem::forget(v);
        if !count.is_null() { unsafe { *count = 4; } }
        if !iids.is_null() { unsafe { *iids = p; } }
        return 0;
    }
    if !count.is_null() { unsafe { *count = 0; } } if !iids.is_null() { unsafe { *iids = core::ptr::null_mut(); } } 0
}
extern "win64" fn rt_get_class_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let name = match if this.is_null() { 0 } else { unsafe { (*this).kind } } {
        K_URI => "Windows.Foundation.Uri", K_URI_FACTORY => "Windows.Foundation.Uri",
        K_PV => "Windows.Foundation.PropertyValue", K_PV_STATICS => "Windows.Foundation.PropertyValue",
        K_MAP => "Windows.Foundation.Collections.ValueSet",
        K_DECODER => "Windows.Foundation.WwwFormUrlDecoder", K_DECODER_FACTORY => "Windows.Foundation.WwwFormUrlDecoder",
        K_ENTRY => "Windows.Foundation.WwwFormUrlDecoderEntry", K_DECODER_VIEW => "Windows.Foundation.Collections.IVectorView`1<WwwFormUrlDecoderEntry>",
        K_DECODER_ITER => "Windows.Foundation.Collections.IIterator`1<WwwFormUrlDecoderEntry>",
        K_STORAGE_FILE => "Windows.Storage.StorageFile", K_STORAGE_FOLDER => "Windows.Storage.StorageFolder",
        K_ASYNC => "Windows.Foundation.IAsyncOperation`1", K_PACKAGE => "Windows.ApplicationModel.Package",
        K_PACKAGE_ID => "Windows.ApplicationModel.PackageId",
        K_XAML_APP => "Microsoft.UI.Xaml.Application", K_WINUI_APP_STATICS => "Microsoft.UI.Xaml.Application",
        K_XAML_WINDOW => "Microsoft.UI.Xaml.Window", K_WINUI_WINDOW_STATICS => "Microsoft.UI.Xaml.Window",
        K_XAML_ELEMENT => "Microsoft.UI.Xaml.UIElement",
        K_XAML_PANEL => "Microsoft.UI.Xaml.Controls.StackPanel",
        K_XAML_BORDER => "Microsoft.UI.Xaml.Controls.Border",
        K_XAML_GRID => "Microsoft.UI.Xaml.Controls.Grid",
        K_XAML_CONTROL => "Microsoft.UI.Xaml.Controls.Button",
        K_XAML_CHECK => "Microsoft.UI.Xaml.Controls.CheckBox",
        K_XAML_TOGGLE => "Microsoft.UI.Xaml.Controls.ToggleSwitch",
        K_XAML_TEXTBOX => "Microsoft.UI.Xaml.Controls.TextBox",
        K_XAML_SLIDER => "Microsoft.UI.Xaml.Controls.Slider",
        K_XAML_ITEMS => "Microsoft.UI.Xaml.Controls.ItemsControl",
        K_XAML_PROGRESS => "Microsoft.UI.Xaml.Controls.ProgressBar",
        K_XAML_RELATIVE => "Microsoft.UI.Xaml.Controls.RelativePanel",
        K_XAML_FLYOUT => "Microsoft.UI.Xaml.Controls.Flyout",
        K_XAML_RATING => "Microsoft.UI.Xaml.Controls.RatingControl",
        K_XAML_CALENDAR => "Microsoft.UI.Xaml.Controls.CalendarView",
        K_XAML_EXPANDER => "Microsoft.UI.Xaml.Controls.Expander",
        K_XAML_READER_STATICS => "Microsoft.UI.Xaml.Markup.XamlReader",
        K_XAML_RENDER_STATICS => "Microsoft.UI.Xaml.Markup.XamlRender",
        K_XAML_RESOURCE_STATICS => "Microsoft.UI.Xaml.ResourceDictionary",
        K_UI_DISPATCHER_QUEUE | K_DISPATCHER_QUEUE_STATICS => "Microsoft.UI.Dispatching.DispatcherQueue",
        K_UI_DISPATCHER => "Microsoft.UI.Dispatching.DispatcherQueueController",
        _ => "",
    };
    unsafe { hs_out(out, name); } 0
}
extern "win64" fn rt_get_trust_level(_this: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }

// ---- Uri parsing -------------------------------------------------------------------
#[derive(Clone, Default)]
struct ParsedUri { scheme: String, user: String, pass: String, host: String, port: i32, path: String, query: String, fragment: String, raw: String }
fn parse_uri(s: &str) -> ParsedUri {
    let mut p = ParsedUri::default();
    p.raw = s.to_string();
    let mut rest = s;
    if let Some(i) = rest.find("://") {
        if rest[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            p.scheme = rest[..i].to_string(); rest = &rest[i + 3..];
        }
    } else if let Some(i) = rest.find(':') {
        if rest[..i].chars().all(|c| c.is_ascii_alphanumeric()) && rest.len() > i + 1 {
            p.scheme = rest[..i].to_string(); rest = &rest[i + 1..];
        }
    }
    if let Some(i) = rest.find('#') { p.fragment = rest[i + 1..].to_string(); rest = &rest[..i]; }
    if let Some(i) = rest.find('?') { p.query = rest[i + 1..].to_string(); rest = &rest[..i]; }
    let (auth, path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "") };
    p.path = if path.is_empty() && !p.scheme.is_empty() && p.scheme != "file" { "/".to_string() } else { path.to_string() };
    let (auth, port) = match auth.rsplit_once(':') {
        Some((a, pt)) if !pt.is_empty() && pt.chars().all(|c| c.is_ascii_digit()) => (a, pt.parse::<i32>().unwrap_or(-1)),
        _ => (auth, -1),
    };
    p.port = port;
    let host = match auth.rsplit_once('@') { Some((u, h)) => { let (un, pw) = u.split_once(':').unwrap_or((u, "")); p.user = un.to_string(); p.pass = pw.to_string(); h } None => auth };
    p.host = host.to_string();
    p
}
/// Percent-decode a URL query component (`%XX` and `+`).
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes(); let mut out = Vec::with_capacity(b.len()); let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| -> Option<u8> { match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), b'A'..=b'F' => Some(c - b'A' + 10), _ => None } };
            if let (Some(x), Some(y)) = (h(b[i+1]), h(b[i+2])) { out.push((x << 4) | y); i += 3; continue; }
        }
        if b[i] == b'+' { out.push(b' '); } else { out.push(b[i]); }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn uri_absolute(p: &ParsedUri) -> String {
    let mut s = String::new();
    if !p.scheme.is_empty() { s.push_str(&p.scheme); s.push_str("://"); }
    if !p.user.is_empty() { s.push_str(&p.user); if !p.pass.is_empty() { s.push(':'); s.push_str(&p.pass); } s.push('@'); }
    s.push_str(&p.host);
    if p.port >= 0 { s.push(':'); s.push_str(&p.port.to_string()); }
    s.push_str(&p.path);
    if !p.query.is_empty() { s.push('?'); s.push_str(&p.query); }
    if !p.fragment.is_empty() { s.push('#'); s.push_str(&p.fragment); }
    s
}
fn uri_domain(p: &ParsedUri) -> String {
    // Domain = host without the leftmost label? WinRT: "www.contoso.com" -> "contoso.com" for 3+ labels; for 2 labels it's the host.
    let parts: Vec<&str> = p.host.split('.').collect();
    if parts.len() >= 3 { parts[1..].join(".") } else { p.host.clone() }
}
fn uri_extension(p: &ParsedUri) -> String {
    let last = p.path.rsplit('/').next().unwrap_or("");
    match last.rfind('.') { Some(i) if i + 1 < last.len() => last[i..].to_string(), _ => String::new() }
}
/// RFC 3986 §5.2.4 remove_dot_segments for an absolute path.
fn remove_dot_segments(path: &str) -> String {
    let mut input: Vec<&str> = path.split('/').collect();
    let mut out: Vec<&str> = Vec::new();
    let abs = path.starts_with('/');
    if abs { input.remove(0); }
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..") || path == "." || path == "..";
    for seg in input {
        match seg {
            "" | "." => {}
            ".." => { out.pop(); }
            other => out.push(other),
        }
    }
    let mut r = String::new();
    if abs { r.push('/'); }
    r.push_str(&out.join("/"));
    if trailing && !r.ends_with('/') { r.push('/'); }
    r
}
/// WinRT Uri.CombineUri(base, relative): RFC 3986 reference resolution (real
/// Windows: ../z.txt against https://example.com/dir/page.html -> https://example.com/z.txt;
/// sub/../z.txt -> /dir/z.txt; ?q=1 keeps the base path and replaces the query).
fn uri_combine_str(base: &ParsedUri, rel: &str) -> String {
    if rel.contains("://") { return rel.to_string(); }
    let mut out = base.clone();
    let mut r = rel.to_string();
    // split fragment / query from the relative reference
    let mut rel_frag = String::new();
    if let Some(i) = r.find('#') { rel_frag = r[i + 1..].to_string(); r.truncate(i); }
    let mut rel_query: Option<String> = None;
    if let Some(i) = r.find('?') { rel_query = Some(r[i + 1..].to_string()); r.truncate(i); }
    if r.is_empty() {
        // same-document reference: keep path, replace query if present, set fragment
        if let Some(q) = rel_query { out.query = q; }
        out.fragment = rel_frag;
        return uri_absolute(&out);
    }
    let merged = if r.starts_with('/') { r.clone() }
        else { let dir = base.path.rsplit_once('/').map(|(d, _)| d).unwrap_or(""); format!("{dir}/{r}") };
    out.path = remove_dot_segments(&merged);
    out.query = rel_query.unwrap_or_default();
    out.fragment = rel_frag;
    uri_absolute(&out)
}
fn make_uri(s: &str) -> *mut RtObj {
    rt_new(vt_uri(), K_URI, Box::into_raw(Box::new(UriData { raw: s.to_string() })) as *mut u8)
}
fn uri_of(this: *mut RtObj) -> ParsedUri { let d = unsafe { &*((*this).ptr as *const UriData) }; parse_uri(&d.raw) }

extern "win64" fn uri_fac_create(_this: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let s = hs_read(h);
    // WinRT validates the scheme; reject obviously invalid URIs.
    let p = parse_uri(&s);
    if p.scheme.is_empty() { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    unsafe { *out = make_uri(&s); } 0
}
extern "win64" fn uri_fac_create_rel(_this: *mut RtObj, base: *mut Hs, rel: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let b = parse_uri(&hs_read(base));
    let combined = uri_combine_str(&b, &hs_read(rel));
    unsafe { *out = make_uri(&combined); } 0
}
extern "win64" fn vt_uri_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUriRuntimeClassFactory: 0-2 IUnknown, 3-5 IInspectable, 6 CreateUri, 7 CreateWithRelativeUri
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            uri_fac_create as usize, uri_fac_create_rel as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn uri_get_absolute(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_get_display(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_get_domain(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_domain(&uri_of(this))); } 0 }
extern "win64" fn uri_get_extension(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_extension(&uri_of(this))); } 0 }
extern "win64" fn uri_get_fragment(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    // Real WinRT: Fragment includes the leading '#' (e.g. "#frag"), or "" when absent.
    let f = uri_of(this).fragment; let v = if f.is_empty() { String::new() } else { format!("#{f}") };
    unsafe { hs_out(out, &v); } 0
}
extern "win64" fn uri_get_host(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).host); } 0 }
extern "win64" fn uri_get_password(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).pass); } 0 }
extern "win64" fn uri_get_path(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).path); } 0 }
extern "win64" fn uri_get_query(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    // Real WinRT: Query includes the leading '?' (e.g. "?x=1&y=2"), or "" when absent.
    let q = uri_of(this).query; let v = if q.is_empty() { String::new() } else { format!("?{q}") };
    unsafe { hs_out(out, &v); } 0
}
extern "win64" fn uri_get_query_parsed(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    let p = uri_of(this);
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let pairs: Vec<(String, String)> = p.query.split('&').filter(|s| !s.is_empty()).map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (pct_decode(k), pct_decode(v)) }).collect();
    unsafe { *out = rt_new(vt_decoder(), K_DECODER, Box::into_raw(Box::new(DecoderData { pairs })) as *mut u8); } 0
}
extern "win64" fn uri_get_raw(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const UriData) }; unsafe { hs_out(out, &d.raw); } 0 }
extern "win64" fn uri_get_scheme(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).scheme); } 0 }
extern "win64" fn uri_get_username(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).user); } 0 }
extern "win64" fn uri_get_port(this: *mut RtObj, out: *mut i32) -> i32 {
    let p = uri_of(this);
    let port = if p.port >= 0 { p.port } else { match p.scheme.as_str() { "http" => 80, "https" => 443, "ftp" => 21, _ => -1 } };
    if !out.is_null() { unsafe { *out = port; } } 0
}
extern "win64" fn uri_get_suspicious(_this: *mut RtObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
extern "win64" fn uri_equals(this: *mut RtObj, other: *mut RtObj, out: *mut u8) -> i32 {
    let eq = if other.is_null() || unsafe { (*other).kind } != K_URI { false } else { uri_absolute(&uri_of(this)).eq_ignore_ascii_case(&uri_absolute(&uri_of(other))) };
    if !out.is_null() { unsafe { *out = eq as u8; } } 0
}
extern "win64" fn uri_combine(this: *mut RtObj, rel: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let combined = uri_combine_str(&uri_of(this), &hs_read(rel));
    unsafe { *out = make_uri(&combined); } 0
}
extern "win64" fn uri_to_string(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_canonical(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn vt_uri() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUriRuntimeClass (17 props + Equals + CombineUri), then
        // IUriRuntimeClassWithAbsoluteCanonicalUri (AbsoluteCanonicalUri, DisplayIri),
        // IStringable (ToString).
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            uri_get_absolute as usize, uri_get_display as usize, uri_get_domain as usize, uri_get_extension as usize, uri_get_fragment as usize,
            uri_get_host as usize, uri_get_password as usize, uri_get_path as usize, uri_get_query as usize, uri_get_query_parsed as usize,
            uri_get_raw as usize, uri_get_scheme as usize, uri_get_username as usize, uri_get_port as usize, uri_get_suspicious as usize,
            uri_equals as usize, uri_combine as usize, uri_canonical as usize, uri_canonical as usize, uri_to_string as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- PropertyValue -------------------------------------------------------------------
fn pv_new(vt: u32, u64v: u64, s: String) -> *mut RtObj { rt_new(vt_pv(), K_PV, Box::into_raw(Box::new(PvData { vt, u64v, s })) as *mut u8) }
// Windows.Foundation.PropertyType enum: Empty 0, UInt8 1, Int16 2, UInt16 3,
// Int32 4, UInt32 5, Int64 6, UInt64 7, Single 8, Double 9, Char16 10,
// Boolean 11, String 12, Inspectable 13, ...
extern "win64" fn pv_create_string(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(12 /* String */, 0, hs_read(h)); } 0 }
extern "win64" fn pv_create_u32(_t: *mut RtObj, v: u32, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(5 /* UInt32 */, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_i32(_t: *mut RtObj, v: i32, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(4 /* Int32 */, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_bool(_t: *mut RtObj, v: u8, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(11 /* Boolean */, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_empty(_t: *mut RtObj, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(0, 0, String::new()); } 0 }
extern "win64" fn pv_create_f64(_t: *mut RtObj, v: f64, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(9 /* Double */, v.to_bits(), String::new()); } 0 }
extern "win64" fn pv_noop_factory(_t: *mut RtObj, _v: u64, _out: *mut *mut RtObj) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn vt_pv_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPropertyValueStatics: 3-5 IInspectable, then CreateEmpty, CreateUInt8,
        // CreateInt16, CreateUInt16, CreateInt32, CreateUInt32, CreateInt64,
        // CreateUInt64, CreateSingle, CreateDouble, CreateChar16, CreateBoolean,
        // CreateString, CreateInspectable, CreateGuid, CreateDateTime, ...
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            pv_create_empty as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_create_i32 as usize, pv_create_u32 as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_noop_factory as usize, pv_create_f64 as usize, pv_noop_factory as usize, pv_create_bool as usize,
            pv_create_string as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn pv_of(this: *mut RtObj) -> &'static PvData { unsafe { &*((*this).ptr as *const PvData) } }
extern "win64" fn pv_get_type(this: *mut RtObj, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).vt; } } 0 }
extern "win64" fn pv_get_u32(this: *mut RtObj, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as u32; } } 0 }
extern "win64" fn pv_get_i32(this: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as i32; } } 0 }
extern "win64" fn pv_get_bool(this: *mut RtObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as u8; } } 0 }
extern "win64" fn pv_get_f64(this: *mut RtObj, out: *mut f64) -> i32 { if !out.is_null() { unsafe { *out = f64::from_bits(pv_of(this).u64v); } } 0 }
extern "win64" fn pv_get_string(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &pv_of(this).s); } 0 }
extern "win64" fn pv_is_numeric(this: *mut RtObj) -> u8 { matches!(pv_of(this).vt, 1..=10) as u8 }
extern "win64" fn pv_noop_out(_this: *mut RtObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn vt_pv() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPropertyValue: Type, IsNumericScalar, GetUInt8, GetInt16, GetUInt16,
        // GetInt32, GetUInt32, GetInt64, GetUInt64, GetSingle, GetDouble,
        // GetChar16, GetBoolean, GetString, GetGuid, GetDateTime, GetTimeSpan,
        // GetPoint, GetSize, GetRect, GetUInt8Array, ..., GetStringArray, ...
        let mut v: Vec<usize> = vec![pv_noop_out as usize; 50];
        for i in 0..6 { v[i] = [rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize][i]; }
        v[6] = pv_get_type as usize; v[7] = pv_is_numeric as usize;
        v[8] = pv_get_u32 as usize; v[9] = pv_get_i32 as usize; v[10] = pv_get_u32 as usize;
        v[11] = pv_get_i32 as usize; v[12] = pv_get_u32 as usize;
        v[15] = pv_get_f64 as usize; v[16] = pv_get_f64 as usize;
        v[18] = pv_get_bool as usize; v[19] = pv_get_string as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- ValueSet / PropertySet (IMap<HSTRING,IInspectable*>) --------------------------
extern "win64" fn map_lookup(this: *mut RtObj, key: *mut Hs, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).ptr as *const MapData) };
    let k = hs_read(key);
    match d.entries.iter().find(|(kk, _)| kk == &k) {
        Some((_, v)) => { unsafe { let o = *v as *mut RtObj; if !o.is_null() { (*o).refs.fetch_add(1, Ordering::SeqCst); } *out = o as *mut c_void; } 0 }
        None => { unsafe { *out = core::ptr::null_mut(); } 0x8007_0057u32 as i32 }
    }
}
extern "win64" fn map_has_key(this: *mut RtObj, key: *mut Hs, out: *mut u8) -> i32 {
    let d = unsafe { &*((*this).ptr as *const MapData) };
    let k = hs_read(key);
    if !out.is_null() { unsafe { *out = d.entries.iter().any(|(kk, _)| kk == &k) as u8; } } 0
}
extern "win64" fn map_insert(this: *mut RtObj, key: *mut Hs, val: *mut RtObj, replaced: *mut u8) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut MapData) };
    let k = hs_read(key);
    if let Some((_, v)) = d.entries.iter_mut().find(|(kk, _)| kk == &k) {
        *v = val as u64; if !replaced.is_null() { unsafe { *replaced = 1; } }
    } else { d.entries.push((k, val as u64)); if !replaced.is_null() { unsafe { *replaced = 0; } } }
    0
}
extern "win64" fn map_remove(this: *mut RtObj, key: *mut Hs) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut MapData) };
    let k = hs_read(key);
    match d.entries.iter().position(|(kk, _)| kk == &k) { Some(i) => { d.entries.remove(i); 0 } None => 0x8007_0057u32 as i32 }
}
extern "win64" fn map_size(this: *mut RtObj, out: *mut u32) -> i32 {
    let d = unsafe { &*((*this).ptr as *const MapData) };
    if !out.is_null() { unsafe { *out = d.entries.len() as u32; } } 0
}
extern "win64" fn map_clear(this: *mut RtObj) -> i32 { let d = unsafe { &mut *((*this).ptr as *mut MapData) }; d.entries.clear(); 0 }
extern "win64" fn map_get_view(this: *mut RtObj, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this; } 0 }
extern "win64" fn vt_map() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IMap<K,V>: 3-5 IInspectable, 6 Lookup, 7 Size (propget), 8 HasKey,
        // 9 GetView, 10 Insert, 11 Replace, 12 Clear, 13 Remove.
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            map_lookup as usize, map_size as usize, map_has_key as usize, map_get_view as usize, map_insert as usize, map_insert as usize, map_clear as usize, map_remove as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn make_map() -> *mut RtObj { rt_new(vt_map(), K_MAP, Box::into_raw(Box::new(MapData { entries: Vec::new() })) as *mut u8) }

// ---- WwwFormUrlDecoder -------------------------------------------------------------
extern "win64" fn dec_fac_create(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let q = hs_read(h);
    // Real Windows WwwFormUrlDecoder: a repeated key keeps only the LAST value,
    // and the enumeration order follows the last occurrences (a=one&b=..&a=three -> b, a).
    let all: Vec<(String, String)> = q.split('&').filter(|s| !s.is_empty()).map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (pct_decode(k), pct_decode(v)) }).collect();
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, v) in all { if let Some(pos) = pairs.iter().position(|(kk, _)| kk.eq_ignore_ascii_case(&k)) { pairs.remove(pos); } pairs.push((k, v)); }
    unsafe { *out = rt_new(vt_decoder(), K_DECODER, Box::into_raw(Box::new(DecoderData { pairs })) as *mut u8); } 0
}
extern "win64" fn vt_decoder_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| { let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize, dec_fac_create as usize]; Box::leak(v.into_boxed_slice()).as_ptr() as usize }) as *const usize
}
extern "win64" fn dec_get_first(this: *mut RtObj, name: *mut Hs, out: *mut *mut Hs) -> i32 {
    let d = unsafe { &*((*this).ptr as *const DecoderData) };
    let k = hs_read(name);
    match d.pairs.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(&k)) { Some((_, v)) => { unsafe { hs_out(out, v); } 0 } None => { unsafe { hs_out(out, ""); } 0 } }
}
extern "win64" fn dec_get_size(this: *mut RtObj, out: *mut u32) -> i32 { let d = unsafe { &*((*this).ptr as *const DecoderData) }; if !out.is_null() { unsafe { *out = d.pairs.len() as u32; } } 0 }
extern "win64" fn dec_get_at(this: *mut RtObj, idx: u32, out: *mut *mut RtObj) -> i32 {
    let d = unsafe { &*((*this).ptr as *const DecoderData) };
    if out.is_null() { return 0x8007_0057u32 as i32; }
    match d.pairs.get(idx as usize) { Some(p) => { unsafe { *out = rt_new(vt_entry(), K_ENTRY, Box::into_raw(Box::new(p.clone())) as *mut u8); } 0 } None => 0x8007_0057u32 as i32 }
}
extern "win64" fn dec_first(this: *mut RtObj, out: *mut *mut RtObj) -> i32 { dec_get_at(this, 0, out) }
extern "win64" fn dec_qi(this: *mut RtObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    if guid_eq(riid, &IID_IVECTORVIEW_DECODER_ENTRY) || guid_eq(riid, &IID_IITERABLE_DECODER_ENTRY)
        || guid_eq(riid, &IID_DECODER_ITERABLE_WIN) || guid_eq(riid, &IID_DECODER_VECTORVIEW_WIN) {
        // View over the same DecoderData (K_DECODER_VIEW -> release must not free).
        let view = rt_new(vt_decoder_view(), K_DECODER_VIEW, unsafe { (*this).ptr });
        unsafe { *out = view as *mut c_void; }
        return 0;
    }
    rt_qi(this, riid, out)
}
extern "win64" fn vt_decoder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWwwFormUrlDecoderRuntimeClass: only GetFirstValueByName at slot 6;
        // Size/GetAt live on the QI'd IVectorView<WwwFormUrlDecoderEntry>.
        let v: Vec<usize> = vec![dec_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dec_get_first as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
/// IVectorView<WwwFormUrlDecoderEntry> / IIterable<...>: shares the decoder's
/// DecoderData (no refcount of its own; the decoder owns the allocation).
/// Slots: 6 First, 7 GetAt, 8 Size, 9 IndexOf, 10 GetMany.
extern "win64" fn vt_decoder_view() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dec_first_iter as usize, dec_get_at as usize, dec_get_size as usize, pv_noop_out as usize, pv_noop_out as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
/// IIterator<WwwFormUrlDecoderEntry>: data = (DecoderData ptr, index).  The
/// decoder object owns the data; the iterator only tracks the index.
extern "win64" fn dec_iter_current(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    let (dp, idx) = unsafe { *( (*this).ptr as *const (*mut DecoderData, usize) ) };
    let d = unsafe { &*dp };
    if out.is_null() { return 0x8007_0057u32 as i32; }
    match d.pairs.get(idx) { Some(p) => { unsafe { *out = rt_new(vt_entry(), K_ENTRY, Box::into_raw(Box::new(p.clone())) as *mut u8); } 0 } None => 0x8007_0057u32 as i32 }
}
extern "win64" fn dec_iter_has_current(this: *mut RtObj, out: *mut u8) -> i32 {
    let (dp, idx) = unsafe { *( (*this).ptr as *const (*mut DecoderData, usize) ) };
    let d = unsafe { &*dp };
    if !out.is_null() { unsafe { *out = (idx < d.pairs.len()) as u8; } } 0
}
extern "win64" fn dec_iter_move_next(this: *mut RtObj, out: *mut u8) -> i32 {
    let p = unsafe { (*this).ptr as *mut (*mut DecoderData, usize) };
    let (dp, idx) = unsafe { *p };
    let d = unsafe { &*dp };
    if idx == usize::MAX { unsafe { (*p).1 = 0; if !out.is_null() { *out = (0 < d.pairs.len()) as u8; } } return 0; }
    let n = idx + 1;
    unsafe { (*p).1 = n; }
    if !out.is_null() { unsafe { *out = (n < d.pairs.len()) as u8; } } 0
}
extern "win64" fn vt_decoder_iter() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dec_iter_current as usize, dec_iter_has_current as usize, dec_iter_move_next as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dec_first_iter(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let dp = unsafe { (*this).ptr as *mut DecoderData };
    // IIterator starts before the first element: MoveNext advances to 0 and reports whether a current item exists.
    let it = rt_new(vt_decoder_iter(), K_DECODER_ITER, Box::into_raw(Box::new((dp, usize::MAX))) as *mut u8);
    unsafe { *out = it; } 0
}
extern "win64" fn entry_get_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const (String, String)) }; unsafe { hs_out(out, &d.0); } 0 }
extern "win64" fn entry_get_value(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const (String, String)) }; unsafe { hs_out(out, &d.1); } 0 }
extern "win64" fn vt_entry() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| { let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize, entry_get_name as usize, entry_get_value as usize]; Box::leak(v.into_boxed_slice()).as_ptr() as usize }) as *const usize
}

// ---- Storage / Async / Package (P5.3) ------------------------------------------------
fn pkg_data() -> PackageData {
    let fam = std::env::var("WINDULATOR_PACKAGE_FAMILY").unwrap_or_default();
    let full = std::env::var("WINDULATOR_PACKAGE_FULL_NAME").unwrap_or_else(|_| if fam.is_empty() { String::new() } else { format!("{fam}_1.0.0.0_x64__8wekyb3d8bbwe") });
    let parts: Vec<&str> = full.split('_').collect();
    let name = parts.first().copied().unwrap_or("").to_string();
    let mut ver = [0u16; 4];
    if let Some(v) = parts.get(1) { for (i, n) in v.split('.').take(4).enumerate() { ver[i] = n.parse().unwrap_or(0); } }
    let arch = match parts.get(2).copied().unwrap_or("x64") { "x86" => 0, "arm64" => 12, _ => 9 };
    let pubid = fam.split_once('_').map(|(_, p)| p).unwrap_or("8wekyb3d8bbwe").to_string();
    let install = std::env::var("WINDULATOR_PACKAGE_PATH").unwrap_or_default();
    PackageData { name: name.clone(), family: fam.clone(), version: ver, publisher: format!("CN={name}"), arch, publisher_id: pubid, full_name: full, install_path: install }
}
fn async_new_obj(result: *mut RtObj) -> *mut RtObj {
    rt_new(vt_async(), K_ASYNC, Box::into_raw(Box::new(AsyncData { result_obj: result, result_str: String::new(), kind: 1, completed_cb: 0, completed_ctx: 0 })) as *mut u8)
}
fn async_new_str(s: String) -> *mut RtObj {
    rt_new(vt_async(), K_ASYNC, Box::into_raw(Box::new(AsyncData { result_obj: core::ptr::null_mut(), result_str: s, kind: 2, completed_cb: 0, completed_ctx: 0 })) as *mut u8)
}
fn async_new_void() -> *mut RtObj {
    rt_new(vt_async(), K_ASYNC, Box::into_raw(Box::new(AsyncData { result_obj: core::ptr::null_mut(), result_str: String::new(), kind: 3, completed_cb: 0, completed_ctx: 0 })) as *mut u8)
}
// IAsyncInfo: 3-5 IInspectable, 6 get_Id(u32*), 7 get_Status(i32*), 8 get_ErrorCode(HRESULT*),
// 9 Cancel(), 10 Close()
// IAsyncOperation<T>: 11 put_Completed(handler), 12 get_Completed(handler*), 13 GetResults(T*)
extern "win64" fn async_get_id(_t: *mut RtObj, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = 1; } } 0 }
extern "win64" fn async_get_status(_t: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 1 /* Completed */; } } 0 }
extern "win64" fn async_get_error(_t: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
extern "win64" fn async_noop(_t: *mut RtObj) -> i32 { 0 }
extern "win64" fn async_put_completed(this: *mut RtObj, handler: *mut c_void) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &mut *((*this).ptr as *mut AsyncData) };
    d.completed_cb = handler as usize;
    // already completed: invoke the handler synchronously (IAsyncOperationCompletedHandler::Invoke(this, status))
    if !handler.is_null() {
        let vt = unsafe { *(handler as *const *const usize) };
        if !vt.is_null() {
            let f: extern "win64" fn(*mut c_void, *mut RtObj, i32) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
            f(handler, this, 1);
        }
    }
    0
}
extern "win64" fn async_get_completed(this: *mut RtObj, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).ptr as *const AsyncData) };
    unsafe { *out = d.completed_cb as *mut c_void; }
    0
}
extern "win64" fn async_get_results(this: *mut RtObj, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).ptr as *const AsyncData) };
    match d.kind {
        1 => { let o = d.result_obj; if !o.is_null() { unsafe { (*o).refs.fetch_add(1, Ordering::SeqCst); *out = o as *mut c_void; } } 0 }
        2 => { unsafe { hs_out(out as *mut *mut Hs, &d.result_str); } 0 }
        _ => { unsafe { *out = core::ptr::null_mut(); } 0 }
    }
}
extern "win64" fn vt_async() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            async_get_id as usize, async_get_status as usize, async_get_error as usize, async_noop as usize, async_noop as usize,
            async_put_completed as usize, async_get_completed as usize, async_get_results as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// IStorageItem: 6 RenameAsyncOverload, 7 RenameAsync, 8 DeleteAsyncOverload, 9 DeleteAsync, 10 GetBasicPropertiesAsync, 11 get_Name, 12 get_Path, 13 get_Attributes, 14 IsOfType
// IStorageFile: 15 get_FileType, 16 get_ContentType, 17 OpenAsync, ...
fn storage_make(path: &str, file: bool) -> *mut RtObj {
    let kind = if file { K_STORAGE_FILE } else { K_STORAGE_FOLDER };
    let vt = if file { vt_storage_file() } else { vt_storage_folder() };
    rt_new(vt, kind, Box::into_raw(Box::new(StorageItemData { path: path.to_string() })) as *mut u8)
}
fn storage_item(this: *mut RtObj) -> &'static StorageItemData { unsafe { &*((*this).ptr as *const StorageItemData) } }
fn path_name(p: &str) -> String {
    // Win32-style backslashes and host slashes both separate components.
    let t = p.trim_end_matches(['\\', '/']);
    t.rsplit(['\\', '/']).next().unwrap_or(t).to_string()
}
extern "win64" fn storage_get_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &path_name(&storage_item(this).path)); } 0 }
extern "win64" fn storage_get_path(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &storage_item(this).path); } 0 }
extern "win64" fn storage_get_attrs(this: *mut RtObj, out: *mut u32) -> i32 {
    let p = &storage_item(this).path; let host = windulator_desktop::host_path(p);
    let meta = windulator_sys::fs::metadata(&host);
    let mut a = 0u32;
    if let Ok(m) = meta { if m.is_dir() { a |= 0x10; } else { a |= 0x20; } }
    if !out.is_null() { unsafe { *out = a; } } 0
}
extern "win64" fn storage_rename_default(this: *mut RtObj, _name: *mut Hs, out: *mut *mut RtObj) -> i32 { if !out.is_null() { unsafe { *out = async_new_void(); } } 0 }
extern "win64" fn storage_delete_default(this: *mut RtObj, out: *mut *mut RtObj) -> i32 { if !out.is_null() { unsafe { *out = async_new_void(); } } 0 }
extern "win64" fn storage_is_of_type(this: *mut RtObj, typ: *mut Hs, out: *mut u8) -> i32 {
    let t = hs_read(typ).to_ascii_lowercase();
    let p = storage_item(this).path.to_ascii_lowercase();
    let ok = p.ends_with(&format!(".{t}"));
    if !out.is_null() { unsafe { *out = ok as u8; } } 0
}
extern "win64" fn storage_noop_out(_t: *mut RtObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn storage_get_filetype(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let n = path_name(&storage_item(this).path);
    let t = n.rsplit_once('.').map(|(_, e)| format!(".{e}")).unwrap_or_default();
    unsafe { hs_out(out, &t); } 0
}
extern "win64" fn storage_get_contenttype(_this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, "application/octet-stream"); } 0 }
extern "win64" fn storage_open_async(_this: *mut RtObj, _mode: u32, out: *mut *mut RtObj) -> i32 { if !out.is_null() { unsafe { *out = async_new_obj(core::ptr::null_mut()); } } 0 }
extern "win64" fn vt_storage_file() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 0-5 IInspectable, 6-14 IStorageItem, 15-... IStorageFile
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            storage_rename_default as usize, storage_rename_default as usize, storage_delete_default as usize, storage_delete_default as usize,
            storage_noop_out as usize, storage_get_name as usize, storage_get_path as usize, storage_get_attrs as usize, storage_is_of_type as usize,
            storage_get_filetype as usize, storage_get_contenttype as usize, storage_open_async as usize,
            storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_storage_folder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IStorageItem (6-14) + IStorageFolder: 15 CreateFileAsync, 16 CreateFolderAsync, 17 GetFileAsync, 18 GetFolderAsync, 19 GetItemAsync, 20 GetFilesAsync, 21 GetFoldersAsync, 22 GetItemsAsync
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            storage_rename_default as usize, storage_rename_default as usize, storage_delete_default as usize, storage_delete_default as usize,
            storage_noop_out as usize, storage_get_name as usize, storage_get_path as usize, storage_get_attrs as usize, storage_is_of_type as usize,
            storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
            storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// StorageFile.GetFileFromPathAsync(path, IAsyncOperation<StorageFile*>**) / StorageFolder.GetFolderFromPathAsync
extern "win64" fn storage_static_get_file(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let p = hs_read(h);
    let host = windulator_desktop::host_path(&p);
    if !std::path::Path::new(&host).is_file() { unsafe { *out = async_new_obj(core::ptr::null_mut()); } return 0; }
    let f = storage_make(&p, true);
    unsafe { *out = async_new_obj(f); } 0
}
extern "win64" fn storage_static_get_folder(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let p = hs_read(h);
    let host = windulator_desktop::host_path(&p);
    if !std::path::Path::new(&host).is_dir() { unsafe { *out = async_new_obj(core::ptr::null_mut()); } return 0; }
    let f = storage_make(&p, false);
    unsafe { *out = async_new_obj(f); } 0
}
extern "win64" fn vt_storage_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IStorageFileStatics: 6 GetFileFromPathAsync, 7 GetFileFromApplicationUriAsync, 8 CreateStreamedFileAsync, ...; IStorageFolderStatics: 6 GetFolderFromPathAsync
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            storage_static_get_file as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
            storage_static_get_folder as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// FileIO statics: 6 ReadTextAsync(file, IAsyncOperation<HSTRING>**), 7 ReadTextAsyncEncoding, 8 ReadBufferAsync,
// 9 WriteTextAsync(file, HSTRING, IAsyncAction**), 10 WriteTextAsyncEncoding, 11 WriteBufferAsync,
// 12 WriteBytesAsync, 13 ReadLinesAsync, 14 WriteLinesAsync, 15 AppendTextAsync, ...
extern "win64" fn fileio_read_text(_t: *mut RtObj, file: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let p = if file.is_null() { String::new() } else { storage_item(file).path.clone() };
    let host = windulator_desktop::host_path(&p);
    let s = windulator_sys::fs::read_to_string(&host).unwrap_or_default();
    unsafe { *out = async_new_str(s); } 0
}
extern "win64" fn fileio_write_text(_t: *mut RtObj, file: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if !out.is_null() { unsafe { *out = async_new_void(); } }
    if file.is_null() { return 0x8007_0057u32 as i32; }
    let p = storage_item(file).path.clone();
    let host = windulator_desktop::host_path(&p);
    let s = hs_read(h);
    let _ = windulator_sys::fs::write(&host, s.as_bytes());
    0
}
extern "win64" fn fileio_append_text(_t: *mut RtObj, file: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if !out.is_null() { unsafe { *out = async_new_void(); } }
    if file.is_null() { return 0x8007_0057u32 as i32; }
    let p = storage_item(file).path.clone();
    let host = windulator_desktop::host_path(&p);
    let s = hs_read(h);
    use windulator_sys::fs::Write;
    if let Ok(mut f) = windulator_sys::fs::OpenOptions::new().create(true).append(true).open(&host) { let _ = f.write_all(s.as_bytes()); }
    0
}
extern "win64" fn vt_fileio_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            fileio_read_text as usize, storage_noop_out as usize, storage_noop_out as usize,
            fileio_write_text as usize, fileio_write_text as usize, storage_noop_out as usize, storage_noop_out as usize,
            storage_noop_out as usize, storage_noop_out as usize, fileio_append_text as usize,
            storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize, storage_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// Package.Current: IPackage { get_Id -> PackageId; get_DisplayName; get_PublisherDisplayName; get_InstalledLocation -> StorageFolder; get_IsFramework; get_IsResourcePackage; get_Dependencies; get_PublisherCertificate }
// IPackageId: 6 get_Name, 7 get_Version (PackageVersion 4x u16 in/out ptr), 8 get_Architecture (u32), 9 get_ResourceId, 10 get_Publisher, 11 get_PublisherId, 12 get_FullName
fn pkg_this(this: *mut RtObj) -> PackageData { if this.is_null() { pkg_data() } else { unsafe { (*((*this).ptr as *const PackageData)).clone() } } }
impl Clone for PackageData { fn clone(&self) -> Self { PackageData { name: self.name.clone(), family: self.family.clone(), version: self.version, publisher: self.publisher.clone(), arch: self.arch, publisher_id: self.publisher_id.clone(), full_name: self.full_name.clone(), install_path: self.install_path.clone() } } }
extern "win64" fn pkg_get_id(_t: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = pkg_data();
    unsafe { *out = rt_new(vt_pkg_id(), K_PACKAGE_ID, Box::into_raw(Box::new(d)) as *mut u8); } 0
}
extern "win64" fn pkg_get_display(_t: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = pkg_data(); unsafe { hs_out(out, &d.name); } 0 }
extern "win64" fn pkg_get_installed(_t: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = pkg_data();
    unsafe { *out = storage_make(&d.install_path, false); } 0
}
extern "win64" fn pkg_get_bool(_t: *mut RtObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
extern "win64" fn pkg_get_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = pkg_this(this); unsafe { hs_out(out, &d.name); } 0 }
extern "win64" fn pkg_get_version(this: *mut RtObj, out: *mut u16) -> i32 {
    let d = pkg_this(this);
    if !out.is_null() { unsafe { for i in 0..4 { *out.add(i) = d.version[i]; } } } 0
}
extern "win64" fn pkg_get_arch(this: *mut RtObj, out: *mut u32) -> i32 { let d = pkg_this(this); if !out.is_null() { unsafe { *out = d.arch; } } 0 }
extern "win64" fn pkg_get_publisher(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = pkg_this(this); unsafe { hs_out(out, &d.publisher); } 0 }
extern "win64" fn pkg_get_publisher_id(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = pkg_this(this); unsafe { hs_out(out, &d.publisher_id); } 0 }
extern "win64" fn pkg_get_full_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = pkg_this(this); unsafe { hs_out(out, &d.full_name); } 0 }
extern "win64" fn vt_pkg_id() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPackageId: 6 get_Name, 7 get_Version, 8 get_Architecture, 9 get_ResourceId, 10 get_Publisher, 11 get_PublisherId, 12 get_FullName
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            pkg_get_name as usize, pkg_get_version as usize, pkg_get_arch as usize, pkg_get_name as usize,
            pkg_get_publisher as usize, pkg_get_publisher_id as usize, pkg_get_full_name as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_package() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPackage: 6 get_Id, 7 get_DisplayName, 8 get_PublisherDisplayName, 9 get_InstalledLocation, 10 get_IsFramework, 11 get_IsResourcePackage, 12 get_Dependencies, 13 get_PublisherCertificate
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            pkg_get_id as usize, pkg_get_display as usize, pkg_get_display as usize, pkg_get_installed as usize,
            pkg_get_bool as usize, pkg_get_bool as usize, storage_noop_out as usize, storage_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn app_static_current(_t: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = pkg_data();
    unsafe { *out = rt_new(vt_package(), K_PACKAGE, Box::into_raw(Box::new(d)) as *mut u8); } 0
}
extern "win64" fn vt_app_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IApplicationStatics: 6 get_Current
        let v: Vec<usize> = vec![
            rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            app_static_current as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- P5.8 WinUI 3 (Microsoft.UI.Xaml) minimal runtime classes ----------------------
// A headless WinUI 3 surface: Application.Start (invokes the Start callback),
// Window (Title/Content/Activate/Close/Closed), UIElement, DispatcherQueue
// (GetForCurrentThread, TryEnqueue invokes the callback synchronously),
// DispatcherQueueController (CreateOnCurrentThread / ShutdownQueueAsync).
// Application/Window are activated by RoGetActivationFactory with their
// statics IID; the probe passes a custom IID (accepted for these classes).
struct XamlAppData { start: usize, started: bool }
struct XamlWindowData { title: String, width: f64, height: f64, content: *mut RtObj, activated: bool, closed: bool, island: *mut c_void, dcomp_device: *mut c_void, hwnd: u64 }
struct XamlElementData {
    kind: String, text: String, width: f64, height: f64,
    children: Vec<*mut RtObj>, desired: (f64, f64), arranged: (f64, f64),
    binding: Option<String>, binding_mode: String, binding_prop: String, fields: Vec<(String, String)>,
    // P5.13: Grid attached properties + definitions, StackPanel orientation
    row: u32, col: u32, cols: Vec<f64>, rows: Vec<f64>,
    cell_w: Vec<f64>, cell_h: Vec<f64>, horizontal: bool,
    checked: bool,
    template: Option<String>,
    // P5.24: DataTemplate (ItemsControl.ItemTemplate) and the item's data fields
    content_template: Option<String>,
    item_fields: Vec<(String, String)>,
    // P5.25: Padding (all sides), Margin (layout offset), CornerRadius
    padding: f64,
    margin: f64,
    corner: f64,
    // P5.26: Foreground hex, IsEnabled, selected index (ListBox)
    foreground: u32,
    enabled: bool,
    selected: i32,
    progress: f64, // ProgressBar Value / Maximum (0..1)
    placeholder: String,
    multiline: bool,
    wrap: bool,
    // P5.29: RelativePanel attached constraints
    rel_above: String,
    rel_below: String,
    rel_left: String,
    rel_right: String,
    rel_align_h: String,
    rel_align_v: String,
    // P5.30: Flyout/MenuFlyout
    flyout_open: bool,
    flyout_placement: String,
    // P5.32: CalendarView year/month/day
    cal_year: i32,
    cal_month: i32,
    cal_day: i32,
    // P5.33: Expander
    expanded: bool,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct XamlPoint { x: f32, y: f32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct XamlSize { w: f64, h: f64 }

extern "win64" fn xaml_app_start(this: *mut RtObj, cb: *mut c_void, ctx: *mut c_void) -> i32 {
    // IApplicationStatics::Start(ApplicationInitializationCallback callback, void* context)
    // In WinUI 3 Start takes an ApplicationInitializationCallback (a delegate
    // object with a vtable: 0-2 IUnknown, 3 Invoke(AppInitializationCallbackParams*)).
    // We call Invoke synchronously with a null params object.
    let _ = this;
    if cb.is_null() { return 0x8007_0057u32 as i32; }
    let vt = unsafe { *(cb as *const *const usize) };
    if vt.is_null() { return 0; }
    let invoke: extern "win64" fn(*mut c_void, *mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
    let _ = invoke(cb, ctx);
    0
}
extern "win64" fn xaml_app_exit(_this: *mut RtObj) -> i32 { 0 }
extern "win64" fn xaml_app_current(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    // Return a fresh Application object (static state is process-global; the
    // probe only needs a valid object).
    unsafe { *out = rt_new(vt_xaml_app(), K_XAML_APP, Box::into_raw(Box::new(XamlAppData { start: 0, started: true })) as *mut u8); }
    0
}
extern "win64" fn vt_xaml_app() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![xaml_noop as usize; 24];
        v[0] = rt_qi as usize; v[1] = rt_addref as usize; v[2] = rt_release as usize; v[3] = rt_get_iids as usize; v[4] = rt_get_class_name as usize; v[5] = rt_get_trust_level as usize;
        v[6] = xaml_app_exit as usize;
        v[7] = xaml_app_start as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn xaml_noop(_this: *mut RtObj) -> i32 { 0 }
extern "win64" fn xaml_noop_out(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0 }

// Window: IWindow (IInspectable + get_Title/put_Title, get_Content/put_Content,
// get_Bounds, get_Visible, get_CoreWindow, get_Dispatcher, get_DispatcherQueue,
// get_ExtendsContentIntoTitleBar/put_, get_SystemBackdrop, get_AppWindow,
// Activate, Close, get_Closed, get_AppWindow...).  Slot order matches the
// WinUI 3 windowsdk C header (IWindow: Title=6, Content=7, Bounds=8, Visible=9,
// CoreWindow=10, Dispatcher=11, DispatcherQueue=12, ExtendsContentIntoTitleBar=13,
// SystemBackdrop=14, AppWindow=15, Activate=16, Close=17, Closed=18, ...).
extern "win64" fn xaml_window_get_title(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let t = unsafe { &*((*this).ptr as *const XamlWindowData) }.title.clone();
    unsafe { hs_out(out, &t); } 0
}
extern "win64" fn xaml_window_put_title(this: *mut RtObj, v: *mut Hs) -> i32 {
    unsafe { (*((*this).ptr as *mut XamlWindowData)).title = hs_read(v); } 0
}
extern "win64" fn xaml_window_put_content(this: *mut RtObj, v: *mut RtObj) -> i32 {
    unsafe { (*((*this).ptr as *mut XamlWindowData)).content = v; if !v.is_null() { (*v).refs.fetch_add(1, Ordering::SeqCst); } } 0
}
extern "win64" fn xaml_window_get_content(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = (*((*this).ptr as *const XamlWindowData)).content; } 0
}
extern "win64" fn xaml_window_get_bounds(this: *mut RtObj, out: *mut u8) -> i32 {
    let d = unsafe { &*((*this).ptr as *const XamlWindowData) };
    if !out.is_null() { unsafe { *(out as *mut f64) = 0.0; *(out.add(8) as *mut f64) = 0.0; *(out.add(16) as *mut f64) = d.width; *(out.add(24) as *mut f64) = d.height; } }
    0
}
extern "win64" fn xaml_window_activate(this: *mut RtObj) -> i32 {
    unsafe { (*((*this).ptr as *mut XamlWindowData)).activated = true; } 0
}
extern "win64" fn xaml_window_close(this: *mut RtObj) -> i32 {
    unsafe { (*((*this).ptr as *mut XamlWindowData)).closed = true; } 0
}
extern "win64" fn xaml_window_get_visible(this: *mut RtObj, out: *mut u8) -> i32 {
    let a = unsafe { (*((*this).ptr as *const XamlWindowData)).activated };
    if !out.is_null() { unsafe { *out = a as u8; } } 0
}
extern "win64" fn xaml_window_get_closed(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    // Closed is an event (TypedEventHandler); a null event token is enough for
    // the headless probe.
    let _ = this; if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0
}
extern "win64" fn vt_xaml_window() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![xaml_noop as usize; 40];
        v[0] = rt_qi as usize; v[1] = rt_addref as usize; v[2] = rt_release as usize; v[3] = rt_get_iids as usize; v[4] = rt_get_class_name as usize; v[5] = rt_get_trust_level as usize;
        v[6] = xaml_window_get_title as usize; v[7] = xaml_window_put_title as usize;
        v[8] = xaml_window_get_content as usize; v[9] = xaml_window_put_content as usize;
        v[10] = xaml_window_get_bounds as usize;
        v[11] = xaml_window_get_visible as usize;
        v[14] = xaml_window_activate as usize;
        v[15] = xaml_window_close as usize;
        v[16] = xaml_window_get_closed as usize;
        v[26] = xaml_win_get_island as usize;
        v[27] = xaml_win_put_island as usize;
        v[28] = xaml_win_get_hwnd as usize;
        v[29] = xaml_win_put_hwnd as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// UIElement: a headless visual element with a kind/text payload (used as
// Window.Content in the probe: Microsoft.UI.Xaml.Controls.TextBlock etc.).
extern "win64" fn xaml_el_get_kind(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let k = unsafe { &*((*this).ptr as *const XamlElementData) }.kind.clone();
    unsafe { hs_out(out, &k); } 0
}
extern "win64" fn xaml_el_get_text(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let t = unsafe { &*((*this).ptr as *const XamlElementData) }.text.clone();
    unsafe { hs_out(out, &t); } 0
}
/// P5.16: Window <-> Composition island (ContentIsland) association.
/// get_Island creates (lazily) a compositor island object that holds a
/// DComp visual; the probe can then SetContent on it through the regular
/// dcomp IDCompositionVisual vtable and Commit via the device.
extern "win64" fn xaml_win_get_island(this: *mut RtObj, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &mut *((*this).ptr as *mut XamlWindowData) };
    if d.island.is_null() {
        let isl = crate::win32k::dcomp::island_new() as *mut c_void;
        d.island = isl;
    }
    unsafe { *out = d.island; }
    /* addref via vtable slot 1 */
    unsafe {
        let vt = *(d.island as *const *const usize);
        let add: extern "win64" fn(*mut c_void) -> u32 = core::mem::transmute(*(vt.add(1)));
        add(d.island);
    }
    0
}
extern "win64" fn xaml_win_put_island(this: *mut RtObj, v: *mut c_void) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut XamlWindowData) };
    d.island = v;
    0
}
extern "win64" fn xaml_win_get_hwnd(this: *mut RtObj, out: *mut u64) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).ptr as *const XamlWindowData) };
    unsafe { *out = d.hwnd; }
    0
}
extern "win64" fn xaml_win_put_hwnd(this: *mut RtObj, h: u64) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut XamlWindowData) };
    d.hwnd = h;
    0
}
fn vt_xaml_base() -> Vec<usize> {
    vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
        xaml_el_get_kind as usize, xaml_el_get_text as usize, xaml_noop as usize]
}
extern "win64" fn vt_xaml_element() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_panel() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_border() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_grid() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_control() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_check() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_toggle() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_textbox() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_expander() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_calendar() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_rating() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_flyout() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_relative() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_progress() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_items() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_slider() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v = vt_xaml_base();
        vt_xaml_layout_tail(&mut v);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- P5.9: layout + XAML markup (XamlReader.Load) --------------------------------
// A tiny XAML parser over the headless element model:
//   <StackPanel> / <Border> / <TextBlock Text="..."/> with XML attributes
//   Width="..." Height="..." (and nested children).  TextBlock has
//   Measure/Arrange + DesiredSize; StackPanel stacks children vertically and
//   Border adds Padding around its single child.  The probe reads
//   Width/Height/DesiredSize/ActualWidth via dedicated slots (see
//   xaml_probe.c) and checks the computed layout rectangles.
struct XamlLayout;
impl XamlLayout {
    fn measure(el: *mut RtObj, avail_w: f64, avail_h: f64) {
        if el.is_null() { return; }
        let (kind, p) = unsafe { ((*el).kind, (*el).ptr as *mut XamlElementData) };
        if p.is_null() { return; }
        let d = unsafe { &mut *p };
        match kind {
            K_XAML_ELEMENT => { // TextBlock: width = text length * 7 (approx), height = 16 unless explicit
                let tw = (d.text.chars().count() as f64) * 7.0;
                let th = 16.0;
                let w = if d.width.is_nan() { tw } else { d.width };
                let h = if d.height.is_nan() { th } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_PANEL => { // StackPanel: vertical (default) or horizontal children
                let mut w = 0.0f64; let mut h = 0.0f64;
                let kids = d.children.clone();
                for k in kids {
                    XamlLayout::measure(k, avail_w, avail_h);
                    if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } {
                        let m = kd.margin * 2.0;
                        if d.horizontal { w += kd.desired.0 + m; h = h.max(kd.desired.1 + m); }
                        else { w = w.max(kd.desired.0 + m); h += kd.desired.1 + m; }
                    }
                }
                let w = if d.width.is_nan() { w } else { d.width };
                let h = if d.height.is_nan() { h } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_GRID => {
                // Grid: children placed by Grid.Row/Grid.Column; Columns/Rows
                // definitions: number (px), * (share of remaining), Auto (max
                // child desired in that column/row).  No definitions => 1x1
                // cell stack (vertical, width = max child, height = sum).
                let kids = d.children.clone();
                if d.cols.is_empty() && d.rows.is_empty() {
                    let mut w = 0.0f64; let mut h = 0.0f64;
                    for k in &kids { XamlLayout::measure(*k, avail_w, avail_h); if let kd = unsafe { &*((**k).ptr as *const XamlElementData) } { w = w.max(kd.desired.0); h += kd.desired.1; } }
                    let w = if d.width.is_nan() { w } else { d.width };
                    let h = if d.height.is_nan() { h } else { d.height };
                    d.desired = (w, h);
                    d.cell_w = vec![w]; d.cell_h = vec![h];
                } else {
                    let ncol = d.cols.len().max(1);
                    let nrow = d.rows.len().max(1);
                    let mut autow = vec![0.0f64; ncol];
                    let mut autoh = vec![0.0f64; nrow];
                    for k in &kids {
                        XamlLayout::measure(*k, avail_w, avail_h);
                        let kd = unsafe { &*((**k).ptr as *const XamlElementData) };
                        let (c, r) = ((kd.col as usize).min(ncol - 1), (kd.row as usize).min(nrow - 1));
                        if d.cols.get(c).map(|v: &f64| v.is_nan()).unwrap_or(true) { autow[c] = autow[c].max(kd.desired.0); }
                        if d.rows.get(r).map(|v: &f64| v.is_nan()).unwrap_or(true) { autoh[r] = autoh[r].max(kd.desired.1); }
                    }
                    let resolve = |defs: &Vec<f64>, autos: &Vec<f64>, avail: f64| -> Vec<f64> {
                        let mut out = vec![0.0f64; defs.len().max(1)];
                        if defs.is_empty() { out[0] = autos.get(0).copied().unwrap_or(0.0); return out; }
                        let mut fixed = 0.0; let mut stars = 0usize;
                        for (i, def) in defs.iter().enumerate() {
                            if def.is_nan() { out[i] = autos.get(i).copied().unwrap_or(0.0); fixed += out[i]; }
                            else if def.is_infinite() { stars += 1; }
                            else { out[i] = *def; fixed += *def; }
                        }
                        if stars > 0 {
                            let rem = (avail - fixed).max(0.0) / stars as f64;
                            for i in 0..defs.len() { if defs[i].is_infinite() { out[i] = rem; } }
                        }
                        out
                    };
                    let cw = resolve(&d.cols, &autow, avail_w);
                    let ch = resolve(&d.rows, &autoh, avail_h);
                    let tw: f64 = cw.iter().sum(); let th: f64 = ch.iter().sum();
                    let w = if d.width.is_nan() { tw } else { d.width };
                    let h = if d.height.is_nan() { th } else { d.height };
                    d.desired = (w, h);
                    d.cell_w = cw; d.cell_h = ch;
                }
            }
            K_XAML_CONTROL | K_XAML_CHECK | K_XAML_TOGGLE => {
                // Button/CheckBox/ToggleSwitch: content text width*7 + padding, height 24.
                let tw = (d.text.chars().count() as f64) * 7.0 + 16.0;
                let w = if d.width.is_nan() { tw } else { d.width };
                let h = if d.height.is_nan() { 24.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_TEXTBOX => {
                // TextBox: text width*7 + 12 padding, height 24 (or explicit).
                // Multiline (AcceptsReturn): height grows with explicit newlines.
                let tw = (d.text.chars().count() as f64) * 7.0 + 12.0;
                let w = if d.width.is_nan() { if d.wrap { tw.max(160.0) } else { tw.max(80.0) } } else { d.width };
                let lines = if d.multiline { d.text.split('\n').count().max(1) } else { 1 };
                let h = if d.height.is_nan() { if d.multiline { (lines as f64) * 16.0 + 8.0 } else { 24.0 } } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_SLIDER => {
                // Slider: horizontal bar 120x20 (or explicit)
                let w = if d.width.is_nan() { 120.0 } else { d.width };
                let h = if d.height.is_nan() { 20.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_EXPANDER => {
                // Expander: header row (text width*7 + 32) x 32, plus content
                // children (vertical stack) when IsExpanded.
                let hw = (d.text.chars().count() as f64) * 7.0 + 32.0;
                let mut w = hw; let mut h = 32.0;
                if d.expanded {
                    let kids = d.children.clone();
                    for k in kids {
                        XamlLayout::measure(k, avail_w, avail_h);
                        if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } {
                            w = w.max(kd.desired.0 + 8.0); h += kd.desired.1;
                        }
                    }
                }
                let w = if d.width.is_nan() { w } else { d.width };
                let h = if d.height.is_nan() { h } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_CALENDAR => {
                // CalendarView: 7x32 columns (224) x (28 header + 6*32 rows = 220).
                let w = if d.width.is_nan() { 224.0 } else { d.width };
                let h = if d.height.is_nan() { 220.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_RATING => {
                // RatingControl: 5 stars of 20px, height 20 (or explicit).
                let w = if d.width.is_nan() { 100.0 } else { d.width };
                let h = if d.height.is_nan() { 20.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_FLYOUT => {
                // Flyout/MenuFlyout: vertical stack of items, 8px padding.
                let kids = d.children.clone();
                let mut w = 0.0f64; let mut h = 0.0f64;
                for k in kids {
                    XamlLayout::measure(k, avail_w, 24.0);
                    if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } {
                        w = w.max(kd.desired.0); h += kd.desired.1.max(24.0);
                    }
                }
                let w = if d.width.is_nan() { w + 16.0 } else { d.width };
                let h = if d.height.is_nan() { h + 16.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_RELATIVE => {
                // RelativePanel: measure all children; width = max, height = sum
                // (the arrange pass positions them by attached constraints).
                let kids = d.children.clone();
                let mut w = 0.0f64; let mut h = 0.0f64;
                for k in kids {
                    XamlLayout::measure(k, avail_w, avail_h);
                    if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } {
                        let m = kd.margin * 2.0;
                        w = w.max(kd.desired.0 + m); h += kd.desired.1 + m;
                    }
                }
                let w = if d.width.is_nan() { w } else { d.width };
                let h = if d.height.is_nan() { h } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_PROGRESS => {
                // ProgressBar: 120x8 track (or explicit)
                let w = if d.width.is_nan() { 120.0 } else { d.width };
                let h = if d.height.is_nan() { 8.0 } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_ITEMS => {
                // ItemsControl/ListBox: items are the child elements (TextBlock/
                // Button/...), each row 24px high; width = max item width + 8 padding.
                let kids = d.children.clone();
                let mut w = 0.0f64; let mut h = 0.0f64;
                for k in kids {
                    XamlLayout::measure(k, avail_w, 24.0);
                    if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } {
                        w = w.max(kd.desired.0); h += kd.desired.1.max(24.0);
                    }
                }
                let w = if d.width.is_nan() { w + 8.0 } else { d.width };
                let h = if d.height.is_nan() { h } else { d.height };
                d.desired = (w, h);
            }
            K_XAML_BORDER => {
                let mut w = 0.0f64; let mut h = 0.0f64;
                let kids = d.children.clone();
                for k in kids { XamlLayout::measure(k, avail_w, avail_h); if let kd = unsafe { &*((*k).ptr as *const XamlElementData) } { w = w.max(kd.desired.0); h = h.max(kd.desired.1); } }
                let pad = d.padding; // Padding attribute (default 8 for the probe)
                let w = if d.width.is_nan() { w + pad * 2.0 } else { d.width };
                let h = if d.height.is_nan() { h + pad * 2.0 } else { d.height };
                d.desired = (w, h);
            }
            _ => {}
        }
    }
    fn arrange(el: *mut RtObj, x: f64, y: f64, w: f64, h: f64) {
        if el.is_null() { return; }
        let (kind, p) = unsafe { ((*el).kind, (*el).ptr as *mut XamlElementData) };
        if p.is_null() { return; }
        let d = unsafe { &mut *p };
        d.arranged = (x, y);
        match kind {
            K_XAML_EXPANDER => {
                if d.expanded {
                    let kids = d.children.clone();
                    let mut cy = y + 32.0;
                    for k in kids {
                        let (kw, kh) = unsafe { &*((*k).ptr as *const XamlElementData) }.desired;
                        XamlLayout::arrange(k, x + 4.0, cy, kw, kh);
                        cy += kh;
                    }
                }
            }
            K_XAML_FLYOUT => {
                let kids = d.children.clone();
                let mut cy = y + 8.0;
                for k in kids {
                    let (kw, kh) = unsafe { &*((*k).ptr as *const XamlElementData) }.desired;
                    let kh = kh.max(24.0);
                    XamlLayout::arrange(k, x + 8.0, cy, kw, kh);
                    cy += kh;
                }
            }
            K_XAML_RELATIVE => {
                // RelativePanel: resolve attached constraints in child order.
                // Name lookup uses the x:Name registry (per element names).
                let kids = d.children.clone();
                let mut placed: Vec<(String, f64, f64, f64, f64)> = Vec::new();
                for k in kids {
                    let (kw, kh, m, above, below, left, right, ah, av) = {
                        let kd = unsafe { &*((*k).ptr as *const XamlElementData) };
                        (kd.desired.0, kd.desired.1, kd.margin, kd.rel_above.clone(), kd.rel_below.clone(),
                         kd.rel_left.clone(), kd.rel_right.clone(), kd.rel_align_h.clone(), kd.rel_align_v.clone())
                    };
                    let name = { let g = xaml_named().lock().unwrap(); g.iter().rev().find(|(o, _, _)| *o == k as usize).map(|(_, n, _)| n.clone()).unwrap_or_default() };
                    let find = |nm: &str, placed: &Vec<(String, f64, f64, f64, f64)>| placed.iter().find(|p| p.0 == nm).cloned();
                    let mut cx = x + m; let mut cy = y + m;
                    if let Some(p) = find(&above, &placed) { cy = p.2 - kh - m; }
                    if let Some(p) = find(&below, &placed) { cy = p.2 + p.4 + m; }
                    if let Some(p) = find(&left, &placed) { cx = p.1 - kw - m; }
                    if let Some(p) = find(&right, &placed) { cx = p.1 + p.3 + m; }
                    if let Some(p) = find(&ah, &placed) { cx = p.1 + (p.3 - kw) / 2.0; }
                    if let Some(p) = find(&av, &placed) { cy = p.2 + (p.4 - kh) / 2.0; }
                    XamlLayout::arrange(k, cx, cy, kw, kh);
                    placed.push((name, cx, cy, kw, kh));
                }
            }
            K_XAML_PANEL => {
                let kids = d.children.clone();
                let mut cy = y; let mut cx = x;
                for k in kids {
                    let (kw, kh, m) = { let kd = unsafe { &*((*k).ptr as *const XamlElementData) }; (kd.desired.0, kd.desired.1, kd.margin) };
                    if d.horizontal { XamlLayout::arrange(k, cx + m, y + m, kw, kh); cx += kw + m * 2.0; }
                    else { XamlLayout::arrange(k, x + m, cy + m, kw, kh); cy += kh + m * 2.0; }
                }
            }
            K_XAML_BORDER => {
                let kids = d.children.clone();
                let pad = d.padding;
                for k in kids { let (kw, kh) = unsafe { &*((*k).ptr as *const XamlElementData) }.desired; XamlLayout::arrange(k, x + pad, y + pad, kw, kh); }
            }
            K_XAML_ITEMS => {
                let kids = d.children.clone();
                let mut cy = y;
                for k in kids {
                    let (kw, kh) = unsafe { &*((*k).ptr as *const XamlElementData) }.desired;
                    let kh = kh.max(24.0);
                    XamlLayout::arrange(k, x + 4.0, cy, kw, kh);
                    cy += kh;
                }
            }
            K_XAML_GRID => {
                let kids = d.children.clone();
                let (cw, ch) = (d.cell_w.clone(), d.cell_h.clone());
                if cw.len() <= 1 && ch.len() <= 1 && cw.get(0).copied().unwrap_or(0.0) == d.desired.0 && ch.get(0).copied().unwrap_or(0.0) == d.desired.1 {
                    // fallback layout for grids without definitions: vertical stack
                    let mut cy = y;
                    for k in kids {
                        let (kw, kh) = unsafe { &*((*k).ptr as *const XamlElementData) }.desired;
                        XamlLayout::arrange(k, x, cy, kw, kh);
                        cy += kh;
                    }
                } else {
                    for k in kids {
                        let kd = unsafe { &*((*k).ptr as *const XamlElementData) };
                        let c = (kd.col as usize).min(cw.len().saturating_sub(1));
                        let r = (kd.row as usize).min(ch.len().saturating_sub(1));
                        let cx: f64 = cw.iter().take(c).sum();
                        let cy: f64 = ch.iter().take(r).sum();
                        let (kw, kh) = kd.desired;
                        XamlLayout::arrange(k, x + cx, y + cy, kw, kh);
                    }
                }
            }
            _ => {}
        }
    }
}

// Layout slots on UIElement-derived objects (beyond the base 9 slots used by
// xaml_el_get_kind/text/noop):
//   9  Measure(availW, availH)   [args as f64 in xmm0/xmm1]
//  10  Arrange(x, y, w, h)       [xmm0..xmm3]
//  11  get_DesiredSize(out f64[2])
//  12  get_Width(out f32) / put_Width
//  13  put_Width(f64)
//  14  get_Height(out f32)
//  15  put_Height(f64)
//  16  get_ActualWidth(out f64)
//  17  get_ActualHeight(out f64)
//  18  get_Text(out HSTRING) / put_Text(HSTRING)
//  19  put_Text(HSTRING)
//  20  get_ChildrenSize() -> u32
//  21  get_ChildAt(i) -> UIElement*
extern "win64" fn xaml_el_measure(this: *mut RtObj, w: f64, h: f64) {
    XamlLayout::measure(this, w, h);
}
extern "win64" fn xaml_el_arrange(this: *mut RtObj, x: f64, y: f64, w: f64, h: f64) {
    let _ = (w, h);
    XamlLayout::arrange(this, x, y, w, h);
}
fn xaml_data(this: *mut RtObj) -> Option<&'static mut XamlElementData> {
    if this.is_null() { return None; }
    let p = unsafe { (*this).ptr as *mut XamlElementData };
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}
extern "win64" fn xaml_el_get_desired(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *(out as *mut f64) = d.desired.0; *(out.add(8) as *mut f64) = d.desired.1; } } }
    0
}
extern "win64" fn xaml_el_put_width(this: *mut RtObj, v: f64) -> i32 { if let Some(d) = xaml_data(this) { d.width = v; } 0 }
extern "win64" fn xaml_el_put_height(this: *mut RtObj, v: f64) -> i32 { if let Some(d) = xaml_data(this) { d.height = v; } 0 }
extern "win64" fn xaml_el_get_actual_w(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *(out as *mut f64) = d.arranged.0; } } }
    0
}
extern "win64" fn xaml_el_get_actual_h(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *(out as *mut f64) = d.arranged.1; } } }
    0
}
extern "win64" fn xaml_el_put_text(this: *mut RtObj, v: *mut Hs) -> i32 {
    let t = hs_read(v);
    if let Some(d) = xaml_data(this) { d.text = t.clone(); }
    xaml_two_way_update(this, &t);
    0
}
extern "win64" fn xaml_el_children_size(this: *mut RtObj) -> u32 { xaml_data(this).map(|d| d.children.len() as u32).unwrap_or(0) }
extern "win64" fn xaml_el_child_at(this: *mut RtObj, idx: u32) -> *mut RtObj {
    xaml_data(this).and_then(|d| d.children.get(idx as usize).copied()).unwrap_or(core::ptr::null_mut())
}
extern "win64" fn xaml_el_add_child(this: *mut RtObj, child: *mut RtObj) -> i32 {
    if let Some(d) = xaml_data(this) { if !child.is_null() { d.children.push(child); xaml_parents().lock().unwrap().push((child as usize, this as usize)); } }
    0
}
extern "win64" fn xaml_el_put_enabled(this: *mut RtObj, v: u8) -> i32 {
    if let Some(d) = xaml_data(this) { d.enabled = v != 0; } 0
}
extern "win64" fn xaml_el_get_enabled(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.enabled as u8; } } } 0
}
extern "win64" fn xaml_el_put_expanded(this: *mut RtObj, v: u8) -> i32 {
    if let Some(d) = xaml_data(this) { d.expanded = v != 0; } 0
}
extern "win64" fn xaml_el_get_expanded(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.expanded as u8; } } } 0
}
extern "win64" fn xaml_el_put_selected_date(this: *mut RtObj, ymd: i32) -> i32 {
    if let Some(d) = xaml_data(this) {
        d.cal_year = ymd / 10000; d.cal_month = (ymd / 100) % 100; d.cal_day = ymd % 100;
    }
    0
}
extern "win64" fn xaml_el_get_selected_date(this: *mut RtObj, out: *mut i32) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.cal_year * 10000 + d.cal_month * 100 + d.cal_day; } } }
    0
}
extern "win64" fn xaml_el_put_isopen(this: *mut RtObj, v: u8) -> i32 {
    if let Some(d) = xaml_data(this) { d.flyout_open = v != 0; } 0
}
extern "win64" fn xaml_el_get_isopen(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.flyout_open as u8; } } } 0
}
extern "win64" fn xaml_el_put_value(this: *mut RtObj, v: f64) -> i32 {
    if let Some(d) = xaml_data(this) { d.progress = v; } 0
}
extern "win64" fn xaml_el_get_value(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *(out as *mut f64) = d.progress; } } } 0
}
extern "win64" fn xaml_el_put_selected(this: *mut RtObj, v: i32) -> i32 {
    if let Some(d) = xaml_data(this) { d.selected = v; } 0
}
extern "win64" fn xaml_el_get_selected(this: *mut RtObj, out: *mut i32) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.selected; } } } 0
}
extern "win64" fn xaml_el_get_checked(this: *mut RtObj, out: *mut u8) -> i32 {
    if let Some(d) = xaml_data(this) { if !out.is_null() { unsafe { *out = d.checked as u8; } } }
    0
}
extern "win64" fn xaml_el_put_checked(this: *mut RtObj, v: u8) -> i32 {
    if let Some(d) = xaml_data(this) { d.checked = v != 0; }
    0
}
extern "win64" fn xaml_el_toggle(this: *mut RtObj) -> i32 {
    if let Some(d) = xaml_data(this) { d.checked = !d.checked; }
    0
}
extern "win64" fn vt_xaml_layout_tail(vt: &mut Vec<usize>) {
    // Extend the UIElement vtable with layout slots (9..22).
    while vt.len() < 42 { vt.push(xaml_noop as usize); }
    vt[26] = xaml_win_get_island as usize;
    vt[27] = xaml_win_put_island as usize;
    vt[28] = xaml_win_get_hwnd as usize;
    vt[29] = xaml_win_put_hwnd as usize;
    vt[30] = xaml_el_put_enabled as usize;
    vt[31] = xaml_el_get_enabled as usize;
    vt[32] = xaml_el_put_selected as usize;
    vt[33] = xaml_el_get_selected as usize;
    vt[34] = xaml_el_put_value as usize;
    vt[35] = xaml_el_get_value as usize;
    vt[36] = xaml_el_put_isopen as usize;
    vt[37] = xaml_el_get_isopen as usize;
    vt[38] = xaml_el_put_selected_date as usize;
    vt[39] = xaml_el_get_selected_date as usize;
    vt[40] = xaml_el_put_expanded as usize;
    vt[41] = xaml_el_get_expanded as usize;
    vt[23] = xaml_el_get_checked as usize;
    vt[24] = xaml_el_put_checked as usize;
    vt[25] = xaml_el_toggle as usize;
    vt[9] = xaml_el_measure as usize;
    vt[10] = xaml_el_arrange as usize;
    vt[11] = xaml_el_get_desired as usize;
    vt[13] = xaml_el_put_width as usize;
    vt[15] = xaml_el_put_height as usize;
    vt[16] = xaml_el_get_actual_w as usize;
    vt[17] = xaml_el_get_actual_h as usize;
    vt[19] = xaml_el_put_text as usize;
    vt[20] = xaml_el_children_size as usize;
    vt[21] = xaml_el_child_at as usize;
    vt[22] = xaml_el_add_child as usize;
}

// Minimal XML parser for XamlReader.Load: element tags + attributes.
#[derive(Clone)]
struct XNode { tag: String, attrs: Vec<(String, String)>, children: Vec<XNode> }

fn xml_decode(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

fn xml_parse(src: &str) -> Option<XNode> {
    let b: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    fn skip_ws(b: &[char], i: &mut usize) { while *i < b.len() && b[*i].is_whitespace() { *i += 1; } }
    fn parse_node(b: &[char], i: &mut usize) -> Option<XNode> {
        skip_ws(b, i);
        if *i >= b.len() || b[*i] != '<' { return None; }
        *i += 1;
        // tag name
        let mut tag = String::new();
        while *i < b.len() && !b[*i].is_whitespace() && b[*i] != '>' && b[*i] != '/' { tag.push(b[*i]); *i += 1; }
        let mut attrs = Vec::new();
        // attributes
        loop {
            skip_ws(b, i);
            if *i >= b.len() { return None; }
            if b[*i] == '/' { *i += 1; skip_ws(b, i); if *i < b.len() && b[*i] == '>' { *i += 1; } return Some(XNode { tag, attrs, children: Vec::new() }); }
            if b[*i] == '>' { *i += 1; break; }
            let mut name = String::new();
            while *i < b.len() && b[*i] != '=' && !b[*i].is_whitespace() && b[*i] != '>' { name.push(b[*i]); *i += 1; }
            skip_ws(b, i);
            if *i < b.len() && b[*i] == '=' { *i += 1; }
            skip_ws(b, i);
            let mut val = String::new();
            if *i < b.len() && (b[*i] == '"' || b[*i] == '\'') {
                let q = b[*i]; *i += 1;
                while *i < b.len() && b[*i] != q { val.push(b[*i]); *i += 1; }
                if *i < b.len() { *i += 1; }
            }
            if !name.is_empty() { attrs.push((name, xml_decode(&val))); }
        }
        let mut children = Vec::new();
        loop {
            skip_ws(b, i);
            if *i >= b.len() { break; }
            if b[*i] == '<' {
                if *i + 1 < b.len() && b[*i + 1] == '/' {
                    // closing tag
                    *i += 2;
                    while *i < b.len() && b[*i] != '>' { *i += 1; }
                    if *i < b.len() { *i += 1; }
                    break;
                }
                if let Some(c) = parse_node(b, i) { children.push(c); } else { break; }
            } else {
                // text content (ignored except for TextBlock via Text attr)
                while *i < b.len() && b[*i] != '<' { *i += 1; }
            }
        }
        Some(XNode { tag, attrs, children })
    }
    parse_node(&b, &mut i)
}

/// Parse Grid definitions like "100,150", "*,Auto" into widths:
/// number -> pixels, "*" -> INFINITY (star), "Auto" -> NAN.
fn xaml_parse_defs(v: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for part in v.split(',') {
        let t = part.trim();
        if t.is_empty() { continue; }
        if t == "*" { out.push(f64::INFINITY); }
        else if t.eq_ignore_ascii_case("Auto") { out.push(f64::NAN); }
        else { out.push(t.parse().unwrap_or(0.0)); }
    }
    out
}
fn xnode_new(n: &XNode) -> *mut RtObj {
    let local = n.tag.rsplit('.').next().unwrap_or(&n.tag);
    let (vtbl, kind) = match local {
        "StackPanel" => (vt_xaml_panel(), K_XAML_PANEL),
        "Border" => (vt_xaml_border(), K_XAML_BORDER),
        "Grid" => (vt_xaml_grid(), K_XAML_GRID),
        "Button" => (vt_xaml_control(), K_XAML_CONTROL),
        "CheckBox" => (vt_xaml_check(), K_XAML_CHECK),
        "RadioButton" => (vt_xaml_check(), K_XAML_CHECK),
        "ToggleSwitch" => (vt_xaml_toggle(), K_XAML_TOGGLE),
        "TextBox" => (vt_xaml_textbox(), K_XAML_TEXTBOX),
        "Slider" => (vt_xaml_slider(), K_XAML_SLIDER),
        "ItemsControl" | "ListBox" | "ListView" => (vt_xaml_items(), K_XAML_ITEMS),
        "ProgressBar" | "ProgressRing" => (vt_xaml_progress(), K_XAML_PROGRESS),
        "RelativePanel" => (vt_xaml_relative(), K_XAML_RELATIVE),
        "Flyout" | "MenuFlyout" => (vt_xaml_flyout(), K_XAML_FLYOUT),
        "RatingControl" => (vt_xaml_rating(), K_XAML_RATING),
        "CalendarView" | "CalendarDatePicker" => (vt_xaml_calendar(), K_XAML_CALENDAR),
        "Expander" => (vt_xaml_expander(), K_XAML_EXPANDER),
        _ => (vt_xaml_element(), K_XAML_ELEMENT),
    };
    let mut d = XamlElementData { kind: local.to_string(), text: String::new(), width: f64::NAN, height: f64::NAN, children: Vec::new(), desired: (0.0, 0.0), arranged: (0.0, 0.0), binding: None, binding_mode: String::from("OneWay"), binding_prop: String::new(), fields: Vec::new(), row: 0, col: 0, cols: Vec::new(), rows: Vec::new(), cell_w: Vec::new(), cell_h: Vec::new(), horizontal: false, checked: false, template: None, content_template: None, item_fields: Vec::new(), padding: 8.0, margin: 0.0, corner: 0.0, foreground: 0x000000, enabled: true, selected: -1, progress: 0.0, placeholder: String::new(), multiline: false, wrap: false, rel_above: String::new(), rel_below: String::new(), rel_left: String::new(), rel_right: String::new(), rel_align_h: String::new(), rel_align_v: String::new(), flyout_open: false, flyout_placement: String::new(), cal_year: 2026, cal_month: 1, cal_day: 1, expanded: false };
    let mut name = String::new();
    let mut style_key = String::new();
    for (k, v) in &n.attrs {
        match k.as_str() {
            "Text" | "Content" => {
                let t = v.trim();
                let bind_src = t.strip_prefix("{Binding ").or_else(|| t.strip_prefix("{x:Bind "));
                if let Some(rest) = bind_src {
                    // {Binding Path} or {Binding Path, Mode=TwoWay} / OneTime
                    let inner = rest.trim_end_matches('}').trim();
                    let mut path = inner.to_string();
                    let mut mode = "OneWay".to_string();
                    for part in inner.split(',') {
                        let p = part.trim();
                        if let Some(m) = p.strip_prefix("Mode=") { mode = m.trim().to_string(); }
                        else if !p.contains('=') && !p.is_empty() { path = p.to_string(); }
                    }
                    d.binding = Some(path);
                    d.binding_mode = mode;
                    d.binding_prop = k.clone();
                } else { d.text = v.clone(); }
            }
            "Width" => d.width = v.parse().unwrap_or(f64::NAN),
            "Height" => d.height = v.parse().unwrap_or(f64::NAN),
            "x:Name" | "Name" => name = v.clone(),
            "Grid.Row" => d.row = v.trim().parse().unwrap_or(0),
            "Grid.Column" => d.col = v.trim().parse().unwrap_or(0),
            "ColumnDefinitions" => d.cols = xaml_parse_defs(v),
            "RowDefinitions" => d.rows = xaml_parse_defs(v),
            "Orientation" => d.horizontal = v.trim().eq_ignore_ascii_case("Horizontal"),
            "IsChecked" => d.checked = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1",
            "Template" => d.template = Some(v.clone()),
            "ItemTemplate" | "ContentTemplate" => d.content_template = Some(v.clone()),
            "Padding" => d.padding = v.trim().parse().unwrap_or(8.0),
            "Margin" => d.margin = v.trim().parse().unwrap_or(0.0),
            "CornerRadius" => d.corner = v.trim().parse().unwrap_or(0.0),
            "Foreground" => {
                let t = v.trim();
                if let Some(hex) = t.strip_prefix('#') {
                    let hex = if hex.len() == 8 { &hex[2..] } else { hex };
                    if let Ok(c) = u32::from_str_radix(hex, 16) { d.foreground = c; }
                } else if let Some(rest) = t.strip_prefix("{ThemeResource ") {
                    let key = rest.trim_end_matches('}').trim().to_string();
                    if let Some(val) = xaml_theme_lookup(&key) { if let Ok(c) = u32::from_str_radix(&val, 16) { d.foreground = c; } }
                }
            }
            "IsEnabled" => d.enabled = !(v.trim().eq_ignore_ascii_case("false") || v.trim() == "0"),
            "SelectedIndex" => d.selected = v.trim().parse().unwrap_or(-1),
            "Value" => d.progress = v.trim().parse().unwrap_or(0.0),
            "PlaceholderText" => d.placeholder = v.clone(),
            "AcceptsReturn" => d.multiline = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1",
            "TextWrapping" => d.wrap = !v.trim().eq_ignore_ascii_case("NoWrap") && !v.trim().is_empty(),
            "RelativePanel.Above" => d.rel_above = v.trim().to_string(),
            "RelativePanel.Below" => d.rel_below = v.trim().to_string(),
            "RelativePanel.LeftOf" => d.rel_left = v.trim().to_string(),
            "RelativePanel.RightOf" => d.rel_right = v.trim().to_string(),
            "RelativePanel.AlignHorizontalCenterWith" => d.rel_align_h = v.trim().to_string(),
            "RelativePanel.AlignVerticalCenterWith" => d.rel_align_v = v.trim().to_string(),
            "IsOpen" => d.flyout_open = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1",
            "Placement" => d.flyout_placement = v.trim().to_string(),
            "IsExpanded" => d.expanded = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1",
            "Header" => { if d.text.is_empty() { d.text = v.clone(); } }
            "SelectedDate" | "Date" => {
                // ISO "YYYY-MM-DD" or "YYYY-MM-DDTHH:MM:SS"
                let t = v.trim();
                let parts: Vec<&str> = t.split(|c| c == '-' || c == 'T').collect();
                if parts.len() >= 3 {
                    d.cal_year = parts[0].parse().unwrap_or(2026);
                    d.cal_month = parts[1].parse().unwrap_or(1);
                    d.cal_day = parts[2].parse().unwrap_or(1);
                }
            }
            "DisplayDate" => {
                let t = v.trim();
                let parts: Vec<&str> = t.split(|c| c == '-' || c == 'T').collect();
                if parts.len() >= 3 {
                    d.cal_year = parts[0].parse().unwrap_or(2026);
                    d.cal_month = parts[1].parse().unwrap_or(1);
                    d.cal_day = parts[2].parse().unwrap_or(1);
                }
            }
            "Foreground" | "Background" | "Fill" => {
                let t = v.trim();
                if let Some(rest) = t.strip_prefix("{ThemeResource ") {
                    let key = rest.trim_end_matches('}').trim().to_string();
                    if let Some(val) = xaml_theme_lookup(&key) { d.fields.push((format!("__theme_{}", k), val)); }
                } else if let Some(hex) = t.strip_prefix('#') {
                    let hex = if hex.len() == 8 { &hex[2..] } else { hex };
                    if u32::from_str_radix(hex, 16).is_ok() { d.fields.push((format!("__{}", k.to_lowercase()), hex.to_string())); }
                }
            }
            "BindingContext" | "DataContext" => {
                // "Name=Value;Other=..." data context
                for kv in v.split(';') {
                    if let Some((k2, v2)) = kv.split_once('=') { d.fields.push((k2.trim().to_string(), v2.trim().to_string())); }
                }
            }
            "Style" => {
                // "{StaticResource key}"
                let t = v.trim();
                if let Some(rest) = t.strip_prefix("{StaticResource ") { style_key = rest.trim_end_matches('}').trim().to_string(); }
            }
            _ => {}
        }
    }
    let o = rt_new(vtbl, kind, Box::into_raw(Box::new(d)) as *mut u8);
    if !name.is_empty() { xaml_named().lock().unwrap().push((o as usize, name, o as usize)); }
    // Apply a StaticResource style (by key) after creation.
    if !style_key.is_empty() {
        let set = { let g = xaml_styles().lock().unwrap(); g.iter().find(|(_, st)| st.key == style_key).map(|(_, st)| st.setters.clone()) };
        if let Some(set) = set { xaml_apply_setters(o, &set); }
    }
    for c in &n.children { let co = xnode_new(c); if let Some(pd) = xaml_data(o) { pd.children.push(co); } if !co.is_null() { xaml_parents().lock().unwrap().push((co as usize, o as usize)); } }
    o
}

/// Collect <Style> nodes from a parsed tree: a Style has TargetType/x:Key
/// attributes and <Setter Property=... Value=.../> children.  Styles are
/// registered globally; ApplyStyles(root) then walks the tree and applies
/// each style whose TargetType matches an element kind.
fn xaml_collect_styles(n: &XNode) {
    let local = n.tag.rsplit('.').next().unwrap_or(&n.tag);
    if local == "Style" {
        let mut st = XamlStyle::default();
        for (k, v) in &n.attrs {
            match k.as_str() {
                "TargetType" => st.target = v.rsplit('.').next().unwrap_or(v).to_string(),
                "x:Key" | "Key" => st.key = v.clone(),
                _ => {}
            }
        }
        for c in &n.children {
            if c.tag.rsplit('.').next().unwrap_or(&c.tag) == "Setter" {
                let mut prop = String::new(); let mut val = String::new();
                for (k, v) in &c.attrs {
                    if k == "Property" { prop = v.clone(); } else if k == "Value" { val = v.clone(); }
                }
                if !prop.is_empty() { st.setters.push((prop, val)); }
            }
        }
        if !st.target.is_empty() { xaml_styles().lock().unwrap().push((0, st)); }
        return;
    }
    for c in &n.children { xaml_collect_styles(c); }
}
fn xnode_new_with_style(n: &XNode) -> *mut RtObj {
    let local = n.tag.rsplit('.').next().unwrap_or(&n.tag);
    if local == "Style" { return core::ptr::null_mut(); }
    let o = xnode_new(n);
    // Apply type-targeted styles (no key required) to this element.
    let kind = unsafe { (*o).kind };
    let kind_name = match kind { K_XAML_PANEL => "StackPanel", K_XAML_BORDER => "Border", K_XAML_GRID => "Grid", K_XAML_CONTROL => "Button", K_XAML_CHECK => "CheckBox", K_XAML_TOGGLE => "ToggleSwitch", K_XAML_TEXTBOX => "TextBox", K_XAML_SLIDER => "Slider", K_XAML_ITEMS => "ItemsControl", K_XAML_PROGRESS => "ProgressBar", K_XAML_RELATIVE => "RelativePanel", K_XAML_FLYOUT => "Flyout", K_XAML_RATING => "RatingControl", K_XAML_CALENDAR => "CalendarView", K_XAML_EXPANDER => "Expander", _ => "TextBlock" };
    let sets: Vec<(String, String)> = { let g = xaml_styles().lock().unwrap(); g.iter().filter(|(_, st)| st.target == kind_name).flat_map(|(_, st)| st.setters.clone()).collect() };
    if !sets.is_empty() { xaml_apply_setters(o, &sets); }
    o
}

/// Resolve {Binding name}: walk the tree inheriting DataContext fields from
/// ancestors; a child's BindingContext/DataContext adds/overrides fields.
/// Parent links (child object -> parent object) so a TwoWay binding can push a
/// TextBox value back into its DataContext and re-resolve dependent bindings.
fn xaml_parents() -> &'static std::sync::Mutex<Vec<(usize, usize)>> {
    static P: std::sync::OnceLock<std::sync::Mutex<Vec<(usize, usize)>>> = std::sync::OnceLock::new();
    P.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn xaml_parent_of(child: *mut RtObj) -> Option<*mut RtObj> {
    let g = xaml_parents().lock().unwrap();
    g.iter().rev().find(|(c, _)| *c == child as usize).map(|(_, p)| *p as *mut RtObj)
}
/// Collect the DataContext field map for a node by walking up the parent chain
/// (outermost first, inner overrides).
fn xaml_context_of(el: *mut RtObj) -> Vec<(String, String)> {
    let mut chain: Vec<*mut RtObj> = Vec::new();
    let mut cur = el;
    while !cur.is_null() { chain.push(cur); cur = xaml_parent_of(cur).unwrap_or(core::ptr::null_mut()); }
    chain.reverse();
    let mut ctx: Vec<(String, String)> = Vec::new();
    for n in chain {
        if let Some(d) = xaml_data(n) {
            for (k, v) in &d.fields { ctx.push((k.clone(), v.clone())); }
        }
    }
    ctx
}
/// TwoWay binding update: when a TextBox with `{Binding Name, Mode=TwoWay}`
/// changes (put_Text), push the new value into the nearest ancestor's
/// DataContext field and re-resolve all bindings in that subtree.
fn xaml_two_way_update(el: *mut RtObj, new_text: &str) {
    let Some(d) = xaml_data(el) else { return; };
    if d.binding_mode != "TwoWay" { return; }
    let Some(path) = d.binding.clone() else { return; };
    // Walk up to the nearest ancestor that declares the field.
    let mut cur = xaml_parent_of(el).unwrap_or(core::ptr::null_mut());
    let mut owner: *mut RtObj = core::ptr::null_mut();
    while !cur.is_null() {
        if let Some(pd) = xaml_data(cur) { if pd.fields.iter().any(|(k, _)| *k == path) { owner = cur; break; } }
        cur = xaml_parent_of(cur).unwrap_or(core::ptr::null_mut());
    }
    if owner.is_null() { return; }
    if let Some(pd) = xaml_data(owner) {
        if let Some(e) = pd.fields.iter_mut().find(|(k, _)| *k == path) { e.1 = new_text.to_string(); }
    }
    // Re-resolve bindings below the owner using its updated context.
    let ctx = xaml_context_of(owner);
    let kids = xaml_data(owner).map(|pd| pd.children.clone()).unwrap_or_default();
    for k in kids { xaml_resolve_bindings(k, &ctx); }
}
fn xaml_resolve_bindings(el: *mut RtObj, ctx: &[(String, String)]) {
    if el.is_null() { return; }
    let Some(d) = xaml_data(el) else { return; };
    let mut merged: Vec<(String, String)> = ctx.to_vec();
    for (k, v) in &d.fields { merged.push((k.clone(), v.clone())); }
    for (k, v) in &d.item_fields { merged.push((k.clone(), v.clone())); }
    if let Some(b) = d.binding.clone() {
        if let Some((_, v)) = merged.iter().rev().find(|(k, _)| *k == b) { d.text = v.clone(); }
    }
    let kids = d.children.clone();
    for k in kids { xaml_resolve_bindings(k, &merged); }
}

/// P5.15: ControlTemplate — a Button/CheckBox with Template="<Border><TextBlock
/// Text=\"{TemplateBinding Content}\"/></Border>" gets its template parsed
/// into a real visual subtree; {TemplateBinding Content} resolves to the
/// control's Content/text, {TemplateBinding IsChecked} to its checked state.
fn xaml_apply_template(o: *mut RtObj) {
    if o.is_null() { return; }
    let (tmpl, text, checked) = match xaml_data(o) { Some(d) => (d.template.clone(), d.text.clone(), d.checked), None => return };
    let Some(src) = tmpl else { return; };
    let sub = src.replace("{TemplateBinding Content}", &text).replace("{TemplateBinding IsChecked}", if checked { "True" } else { "False" });
    if std::env::var_os("WINDULATOR_TRACE_XAML").is_some() { eprintln!("[xaml] template src={:?}", sub); }
    if let Some(node) = xml_parse(&sub) {
        let child = xaml_build(&node);
        if !child.is_null() {
            if let Some(pd) = xaml_data(o) { pd.children.clear(); pd.children.push(child); }
            xaml_parents().lock().unwrap().push((child as usize, o as usize));
        }
    }
}

/// Load styles+r of a tree via xnode_new_with_style (used by XamlReader.Load)./// Load styles+r of a tree via xnode_new_with_style (used by XamlReader.Load).
/// Render a DataTemplate node's children into a fresh tree for one item.
/// Each child element may carry `{Binding Field}` (or `{x:Bind Field}`); the
/// item's data fields are substituted into a synthetic DataContext.
fn xaml_build_item_template(tmpl: &XNode, item: &[(String, String)]) -> *mut RtObj {
    // DataTemplate's single child is the item root (e.g. <StackPanel> or <TextBlock>);
    // an inline ItemTemplate attribute may instead give the root element directly.
    let local = tmpl.tag.rsplit('.').next().unwrap_or(&tmpl.tag);
    let root_node: Option<&XNode> = if local == "DataTemplate" {
        tmpl.children.iter().find(|c| {
            let t = c.tag.rsplit('.').next().unwrap_or(&c.tag);
            t != "Style" && t != "DataTemplate"
        })
    } else { Some(tmpl) };
    let Some(rn) = root_node else { return core::ptr::null_mut(); };
    let o = xaml_build(rn);
    if o.is_null() { return o; }
    if let Some(d) = xaml_data(o) { d.item_fields = item.to_vec(); }
    // Resolve {Binding}/{x:Bind} inside the instantiated subtree using the item fields.
    xaml_resolve_bindings(o, item);
    o
}

fn xaml_build(n: &XNode) -> *mut RtObj {
    let local = n.tag.rsplit('.').next().unwrap_or(&n.tag);
    if local == "Style" { return core::ptr::null_mut(); }
    let o = xnode_new_with_style(n);
    // children were already built by xnode_new (which does not apply styles);
    // rebuild children applying styles for a consistent result.
    if let Some(pd) = xaml_data(o) {
        pd.children.clear();
        // Collect a DataTemplate node if the parent is an ItemsControl.
        let mut dt_node: Option<XNode> = None;
        for c in &n.children {
            let cl = c.tag.rsplit('.').next().unwrap_or(&c.tag);
            if cl == "Style" { continue; }
            if cl == "DataTemplate" {
                if pd.content_template.is_some() { dt_node = Some(c.clone()); }
                continue;
            }
            let co = xaml_build(c);
            if !co.is_null() { pd.children.push(co); xaml_parents().lock().unwrap().push((co as usize, o as usize)); }
        }
        // P5.24: ItemsControl with an ItemTemplate: each child is an item whose
        // text (Text/Content attribute) becomes a data field named "Name" plus
        // the element's own text; the template is instantiated per item and the
        // item's binding fields are substituted.
        // Inline ItemTemplate attribute form: parse the stored XML into a node.
        if dt_node.is_none() && unsafe { (*o).kind == K_XAML_ITEMS } {
            if let Some(xml) = pd.content_template.clone() {
                dt_node = xml_parse(&xml);
            }
        }
        if let (Some(tmpl), true) = (dt_node, unsafe { (*o).kind == K_XAML_ITEMS }) {
            let tmpl_xml = xnode_to_xml(&tmpl);
            pd.content_template = Some(tmpl_xml.clone());
            let mut new_kids: Vec<*mut RtObj> = Vec::new();
            for k in pd.children.clone() {
                let item_text = xaml_data(k).map(|kd| kd.text.clone()).unwrap_or_default();
                let mut fields: Vec<(String, String)> = Vec::new();
                fields.push(("Name".to_string(), item_text.clone()));
                fields.push(("Text".to_string(), item_text.clone()));
                if let Some(kd) = xaml_data(k) { for (fk, fv) in &kd.fields { fields.push((fk.clone(), fv.clone())); } }
                let inst = xaml_build_item_template(&tmpl, &fields);
                if !inst.is_null() {
                    new_kids.push(inst);
                    xaml_parents().lock().unwrap().push((inst as usize, o as usize));
                } else {
                    new_kids.push(k);
                }
            }
            pd.children = new_kids;
        }
    }
    xaml_apply_template(o);
    o
}

/// Serialize a parsed XNode back to XML (for DataTemplate instantiation and
/// ContentTemplate storage).
fn xnode_to_xml(n: &XNode) -> String {
    let mut out = String::new();
    out.push('<'); out.push_str(&n.tag);
    for (k, v) in &n.attrs { out.push(' '); out.push_str(k); out.push_str("=\""); out.push_str(&v.replace('&', "&amp;").replace('"', "&quot;")); out.push('"'); }
    if n.children.is_empty() { out.push_str("/>"); return out; }
    out.push('>');
    for c in &n.children { out.push_str(&xnode_to_xml(c)); }
    out.push_str("</"); out.push_str(&n.tag); out.push('>');
    out
}

// ---- P5.10: x:Name lookup + Styles (StaticResource) + inline Binding ------------
// A tiny global name registry: elements with x:Name are recorded so
// XamlReader.FindName (per root) or the probe's named lookup can retrieve
// them.  Styles are attached via a <StackPanel.Resources><Style TargetType=...
// x:Key=.../></StackPanel.Resources> convention (probe uses the simpler
// `<Style>` attribute form below); each Style stores setters (Property, Value)
// that the loader applies to every matching element type in its subtree.
#[derive(Clone, Default)]
struct XamlStyle { target: String, key: String, setters: Vec<(String, String)> }
fn xaml_styles() -> &'static std::sync::Mutex<Vec<(usize, XamlStyle)>> {
    static S: std::sync::OnceLock<std::sync::Mutex<Vec<(usize, XamlStyle)>>> = std::sync::OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn xaml_named() -> &'static std::sync::Mutex<Vec<(usize, String, usize)>> {
    static N: std::sync::OnceLock<std::sync::Mutex<Vec<(usize, String, usize)>>> = std::sync::OnceLock::new();
    N.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn xaml_apply_setters(o: *mut RtObj, setters: &[(String, String)]) {
    if o.is_null() || setters.is_empty() { return; }
    let Some(d) = xaml_data(o) else { return; };
    for (prop, val) in setters {
        match prop.as_str() {
            "Text" => d.text = val.clone(),
            "Width" => d.width = val.parse().unwrap_or(d.width),
            "Height" => d.height = val.parse().unwrap_or(d.height),
            _ => {}
        }
    }
}

// ---- P5.21: ThemeResource / ResourceDictionary --------------------------------
fn xaml_theme() -> &'static std::sync::Mutex<Vec<(String, u32)>> {
    static T: std::sync::OnceLock<std::sync::Mutex<Vec<(String, u32)>>> = std::sync::OnceLock::new();
    T.get_or_init(|| std::sync::Mutex::new(vec![
        ("SystemAccentColor".into(), 0x0078d7),
        ("ControlFillColorDefault".into(), 0xe0e0e0),
        ("TextFillColorPrimary".into(), 0x000000),
        ("TextFillColorSecondary".into(), 0x808080),
        ("SolidBackgroundFillColorBase".into(), 0xffffff),
        ("ControlStrokeColorDefault".into(), 0x808080),
    ]))
}
fn xaml_theme_lookup(key: &str) -> Option<String> {
    let g = xaml_theme().lock().unwrap();
    g.iter().find(|(k, _)| k == key).map(|(_, v)| format!("{:06x}", v))
}
extern "win64" fn res_get(_this: *mut RtObj, key: *mut Hs, out: *mut u32) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let k = hs_read(key);
    let g = xaml_theme().lock().unwrap();
    match g.iter().find(|(kk, _)| *kk == k) {
        Some((_, v)) => { unsafe { *out = *v; } 0 }
        None => { unsafe { *out = 0; } 0x8007_0057u32 as i32 }
    }
}
extern "win64" fn res_set(_this: *mut RtObj, key: *mut Hs, val: u32) -> i32 {
    let k = hs_read(key);
    let mut g = xaml_theme().lock().unwrap();
    if let Some(e) = g.iter_mut().find(|(kk, _)| *kk == k) { e.1 = val; } else { g.push((k, val)); }
    0
}
extern "win64" fn vt_xaml_resource_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            res_get as usize, res_set as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// XamlReader statics: slot 6 = Load(HSTRING xaml) -> IInspectable*
extern "win64" fn xaml_reader_load(_this: *mut RtObj, xaml: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let src = hs_read(xaml);
    if std::env::var_os("WINDULATOR_TRACE_XAML").is_some() { eprintln!("[xaml] len={} src={:?}", src.len(), src); }
    match xml_parse(&src).map(|n| { xaml_collect_styles(&n); let r = xaml_build(&n); xaml_resolve_bindings(r, &[]); r }) {
        Some(o) => { unsafe { *out = o; } 0 }
        None => { unsafe { *out = core::ptr::null_mut(); } 0x8007_0057u32 as i32 } // E_INVALIDARG
    }
}
/// XamlReader statics slot 7: FindName(HSTRING) -> element with x:Name
extern "win64" fn xaml_reader_find_name(_this: *mut RtObj, name: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let want = hs_read(name);
    let found = { let g = xaml_named().lock().unwrap(); g.iter().rev().find(|(_, n, _)| *n == want).map(|(_, _, p)| *p).unwrap_or(0) };
    unsafe { *out = found as *mut RtObj; }
    if found == 0 { 0x8007_0057u32 as i32 } else { 0 }
}
extern "win64" fn vt_xaml_reader_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            xaml_reader_load as usize, xaml_reader_find_name as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- P5.18: minimal XAML visual renderer (D2D software rendering) ---------------
// Render the XAML tree into an ID2D1DeviceContext target (an ID2D1Bitmap1)
// using the real D2D primitives (Clear, FillRectangle via brushes, DrawText
// via DWrite TextLayout).  It mirrors what WinUI does when painting a
// ContentIsland: walk the visual tree in layout order and rasterize.
// The probe creates the D2D factory/device/context, gets the bitmap from
// DC::CreateBitmap1, calls RenderTree(root, bmp) and maps/inspects pixels.
//
// C ABI exported from win32k::d2d as d2d_draw_text_simple(ctx, x, y, text).
fn xaml_render_walk(el: *mut RtObj, dc: *mut c_void, ox: f64, oy: f64) {
    if el.is_null() { return; }
    let Some(d) = xaml_data(el) else { return; };
    let kind = unsafe { (*el).kind };
    let x = ox + d.arranged.0; let y = oy + d.arranged.1;
    let w = d.desired.0; let h = d.desired.1;
    match kind {
        K_XAML_ELEMENT => {
            // TextBlock: draw text at (x+2, y+2); Foreground hex respected,
            // disabled elements use the secondary text color.
            if !d.text.is_empty() {
                let s = hs_new(&d.text);
                let col = if !d.enabled { 0x00808080 } else { d.foreground };
                let r = crate::win32k::d2d::xaml_draw_text_color(dc, (x + 2.0) as f32, (y + 2.0) as f32, s as *const c_void, 12.0, col);
                let _ = r;
                /* release the HSTRING we created (Windows-string lifetime is
                   process-wide in our emulator; ignore) */
            }
        }
        K_XAML_BORDER => {
            // Border: optional Background fill (incl. ThemeResource), corner
            // radius (rounded corners via per-pixel masking), 1px gray stroke.
            let fill = d.fields.iter().find(|(k, _)| k == "__theme_Fill" || k == "__theme_Background" || k == "__fill")
                .and_then(|(_, v)| u32::from_str_radix(v, 16).ok());
            if let Some(col) = fill {
                if d.corner > 0.0 {
                    crate::win32k::d2d::xaml_fill_round_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, d.corner as f32, col);
                } else {
                    crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, col);
                }
            }
            if d.corner > 0.0 {
                crate::win32k::d2d::xaml_draw_round_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, d.corner as f32, 0x00808080);
            } else {
                crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00808080);
            }
        }
        K_XAML_PANEL | K_XAML_RELATIVE => {
            // StackPanel / RelativePanel: nothing special, children drawn below
        }
        K_XAML_EXPANDER => {
            // Expander: header row (light fill + border + chevron + header text),
            // content background when expanded.
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + 32.0) as f32, 0x00f0f0f0);
            crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + 32.0) as f32, 0x00808080);
            let chev = if d.expanded { "v" } else { ">" };
            let cs = hs_new(chev);
            crate::win32k::d2d::xaml_draw_text_color(dc, (x + 8.0) as f32, (y + 8.0) as f32, cs as *const c_void, 12.0, 0x000000);
            if !d.text.is_empty() {
                let s = hs_new(&d.text);
                crate::win32k::d2d::xaml_draw_text_color(dc, (x + 24.0) as f32, (y + 8.0) as f32, s as *const c_void, 12.0, 0x000000);
            }
            if d.expanded {
                crate::win32k::d2d::xaml_fill_rect(dc, x as f32, (y + 32.0) as f32, (x + w) as f32, (y + h) as f32, 0x00ffffff);
            }
        }
        K_XAML_CALENDAR => {
            // CalendarView: white surface + border, header with "YYYY-MM", and
            // a 7-column day grid; the selected day gets the accent fill.
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00ffffff);
            crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00808080);
            let hdr = format!("{}-{:02}", d.cal_year, d.cal_month);
            let hs = hs_new(&hdr);
            crate::win32k::d2d::xaml_draw_text_color(dc, (x + 6.0) as f32, (y + 4.0) as f32, hs as *const c_void, 12.0, 0x000000);
            let days_in_month = match d.cal_month { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, _ => if (d.cal_year % 4 == 0 && d.cal_year % 100 != 0) || d.cal_year % 400 == 0 { 29 } else { 28 } };
            for day in 1..=days_in_month {
                let idx = (day - 1) as i32;
                let cx = x + 4.0 + (idx % 7) as f64 * 31.0;
                let cy = y + 28.0 + (idx / 7) as f64 * 32.0;
                if day == d.cal_day {
                    crate::win32k::d2d::xaml_fill_rect(dc, cx as f32, cy as f32, (cx + 28.0) as f32, (cy + 28.0) as f32, 0x000078d7);
                }
                let ds = hs_new(&day.to_string());
                crate::win32k::d2d::xaml_draw_text_color(dc, (cx + 6.0) as f32, (cy + 6.0) as f32, ds as *const c_void, 12.0, if day == d.cal_day { 0x00ffffff } else { 0x000000 });
            }
        }
        K_XAML_RATING => {
            // RatingControl: Value stars filled with accent (0x0078D7), rest c0c0c0.
            let n = d.progress.round().clamp(0.0, 5.0) as i32;
            for i in 0..5 {
                let sx = (x + i as f64 * 20.0 + 2.0) as f32;
                let sy = (y + 2.0) as f32;
                let col = if i < n { 0x000078d7 } else { 0x00c0c0c0 };
                crate::win32k::d2d::xaml_fill_rect(dc, sx, sy, sx + 16.0, sy + 16.0, col);
            }
        }
        K_XAML_FLYOUT => {
            // Flyout: light-dismiss overlay panel — soft shadow, white surface,
            // 1px border; only drawn when IsOpen (or always in probes with IsOpen=true).
            if d.flyout_open {
                crate::win32k::d2d::xaml_fill_rect(dc, (x + 4.0) as f32, (y + 4.0) as f32, (x + w + 4.0) as f32, (y + h + 4.0) as f32, 0x00d0d0d0);
                crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00ffffff);
                crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00808080);
            }
        }
        K_XAML_GRID => {
            // Grid: nothing special
        }
        K_XAML_TEXTBOX => {
            // TextBox: white fill + gray border + text; empty TextBox shows
            // PlaceholderText in secondary gray; multiline draws each line.
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00ffffff);
            crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, if d.enabled { 0x00808080 } else { 0x00c0c0c0 });
            if d.text.is_empty() {
                if !d.placeholder.is_empty() {
                    let s = hs_new(&d.placeholder);
                    crate::win32k::d2d::xaml_draw_text_color(dc, (x + 4.0) as f32, (y + 4.0) as f32, s as *const c_void, 12.0, 0x00808080);
                }
            } else if d.multiline {
                for (i, line) in d.text.split('\n').enumerate() {
                    let s = hs_new(line);
                    crate::win32k::d2d::xaml_draw_text_color(dc, (x + 4.0) as f32, (y + 4.0 + i as f64 * 16.0) as f32, s as *const c_void, 12.0, d.foreground);
                }
            } else {
                let s = hs_new(&d.text);
                crate::win32k::d2d::xaml_draw_text_color(dc, (x + 4.0) as f32, (y + 4.0) as f32, s as *const c_void, 12.0, d.foreground);
            }
        }
        K_XAML_ITEMS => {
            // ItemsControl/ListBox: white background, gray border, 1px row
            // separators; SelectedIndex paints an accent row highlight.
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00ffffff);
            let mut cy = y;
            for (idx, k) in d.children.iter().enumerate() {
                let kp = *k;
                if let kd = unsafe { &*((*kp).ptr as *const XamlElementData) } {
                    let kh = kd.desired.1.max(24.0);
                    if d.selected == idx as i32 {
                        crate::win32k::d2d::xaml_fill_rect(dc, (x + 1.0) as f32, cy as f32, (x + w - 1.0) as f32, (cy + kh) as f32, 0x00cce8ff);
                    }
                    cy += kh;
                    if cy < y + h { crate::win32k::d2d::xaml_draw_rect(dc, x as f32, cy as f32, (x + w) as f32, cy as f32, 0x00d0d0d0); }
                }
            }
            crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00808080);
        }
        K_XAML_PROGRESS => {
            // ProgressBar: 0xC0C0C0 track + accent fill proportional to Value.
            let frac = d.progress.clamp(0.0, 1.0);
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, 0x00c0c0c0);
            if frac > 0.0 {
                crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w * frac) as f32, (y + h) as f32, 0x000078d7);
            }
        }
        K_XAML_SLIDER => {
            // Slider: track 0xC0C0C0 across the middle + thumb 10x14 at the left
            let cy = (y + h / 2.0) as f32;
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, cy - 2.0, (x + w) as f32, cy + 2.0, 0x00c0c0c0);
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, (y + 2.0) as f32, (x + 10.0) as f32, (y + h - 2.0) as f32, 0x000078d7);
        }
        K_XAML_CONTROL | K_XAML_CHECK | K_XAML_TOGGLE => {
            // Control: light gray fill (or ThemeResource fill) + border;
            // disabled controls use a dimmer fill and gray text.
            let fill = d.fields.iter().find(|(k, _)| k == "__theme_Fill" || k == "__theme_Background")
                .and_then(|(_, v)| u32::from_str_radix(v, 16).ok()).unwrap_or(if d.enabled { 0x00e0e0e0 } else { 0x00f0f0f0 });
            crate::win32k::d2d::xaml_fill_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, fill);
            crate::win32k::d2d::xaml_draw_rect(dc, x as f32, y as f32, (x + w) as f32, (y + h) as f32, if d.enabled { 0x00808080 } else { 0x00c0c0c0 });
            if !d.text.is_empty() {
                let s = hs_new(&d.text);
                let col = if !d.enabled { 0x00808080 } else { d.foreground };
                crate::win32k::d2d::xaml_draw_text_color(dc, (x + 6.0) as f32, (y + 4.0) as f32, s as *const c_void, 12.0, col);
            }
        }
        _ => {}
    }
    let kids = d.children.clone();
    for k in kids { xaml_render_walk(k, dc, 0.0, 0.0); }
}

/// XamlRender::RenderTree(root, ID2D1DeviceContext* target): the target is a
/// ID2D1Bitmap1 (from DC::CreateBitmap1); we draw through a temporary
/// device-context wrapper (d2d::xaml_begin / xaml_fill_rect / xaml_draw_text /
/// xaml_draw_rect / xaml_end) so the same code path as D2D is used.
extern "win64" fn xaml_render_tree(root: *mut RtObj, dc: *mut c_void) -> i32 {
    if root.is_null() || dc.is_null() { return 0x8007_0057u32 as i32; }
    // BeginDraw + Clear(white) on the D2D context
    crate::win32k::d2d::xaml_begin(dc);
    xaml_render_walk(root, dc, 0.0, 0.0);
    crate::win32k::d2d::xaml_end(dc);
    0
}
/// XamlRender class factory: statics object with slot 6 = RenderTree(root, dc)
extern "win64" fn xaml_render_statics_render(_this: *mut RtObj, root: *mut RtObj, dc: *mut c_void) -> i32 {
    xaml_render_tree(root, dc)
}
/// RenderWindow(root, Window*): rasterize the XAML tree into a D2D bitmap and
/// compose it to the Window's HWND through the Composition island bridge.
/// Returns 0 on success.
extern "win64" fn xaml_render_window(root: *mut RtObj, win: *mut RtObj) -> i32 {
    if root.is_null() || win.is_null() { return 0x8007_0057u32 as i32; }
    let (hwnd, island) = {
        let d = unsafe { &mut *((*win).ptr as *mut XamlWindowData) };
        if d.island.is_null() { d.island = crate::win32k::dcomp::island_new() as *mut c_void; }
        (d.hwnd, d.island as *mut crate::win32k::dcomp::CompObj)
    };
    if hwnd == 0 { return 0x8007_0057u32 as i32; }
    // layout + render into a bitmap sized by the root desired (min 1x1)
    XamlLayout::measure(root, 800.0, 600.0);
    XamlLayout::arrange(root, 0.0, 0.0, 800.0, 600.0);
    let (w, h) = xaml_data(root).map(|d| (d.desired.0.max(1.0) as u32, d.desired.1.max(1.0) as u32)).unwrap_or((1, 1));
    let bmp = crate::win32k::d2d::dcomp_make_bitmap1(w, h);
    let dc = crate::win32k::d2d::dcomp_make_dc();
    crate::win32k::d2d::dcomp_set_dc_target(dc, bmp);
    xaml_render_tree(root, dc as *mut c_void);
    crate::win32k::dcomp::island_present(island, hwnd, bmp)
}
extern "win64" fn xaml_render_statics_render_window(_this: *mut RtObj, root: *mut RtObj, win: *mut RtObj) -> i32 {
    xaml_render_window(root, win)
}
extern "win64" fn vt_xaml_render_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            xaml_render_statics_render as usize, xaml_render_statics_render_window as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// DispatcherQueue: GetForCurrentThread (static), TryEnqueue(callback) ->
// invokes the callback synchronously (headless), HasThreadAccess -> true.
extern "win64" fn dq_get_for_current_thread(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = rt_new(vt_dq(), K_UI_DISPATCHER_QUEUE, Box::into_raw(Box::new(0u8)) as *mut u8); } 0
}
extern "win64" fn dq_try_enqueue(_this: *mut RtObj, cb: *mut c_void) -> i32 {
    // DispatcherQueueHandler is a delegate: 0-2 IUnknown, 3 Invoke().
    if cb.is_null() { return 0; }
    let vt = unsafe { *(cb as *const *const usize) };
    if vt.is_null() { return 0; }
    let invoke: extern "win64" fn(*mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
    let _ = invoke(cb);
    1
}
extern "win64" fn dq_has_thread_access(_this: *mut RtObj) -> u8 { 1 }
extern "win64" fn vt_dq() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDispatcherQueue: 0-2 IUnknown, 3-5 IInspectable, 6 TryEnqueue(handler),
        // 7 TryEnqueueWithPriority, 8 TryEnqueueWithPriority2, 9 GetForCurrentThread (static on statics)
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dq_try_enqueue as usize, dq_try_enqueue as usize, dq_try_enqueue as usize, dq_has_thread_access as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_dq_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dq_get_for_current_thread as usize, dq_try_enqueue as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dqc_create_on_current_thread(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = rt_new(vt_dq(), K_UI_DISPATCHER_QUEUE, Box::into_raw(Box::new(0u8)) as *mut u8); } 0
}
extern "win64" fn xaml_statics_noop(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0 }
extern "win64" fn vt_xaml_app_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IApplicationStatics: 6 Start(callback, context), 7 Exit()
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            xaml_app_start as usize, xaml_app_exit as usize, xaml_statics_noop as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_xaml_window_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWindowStatics: 6 get_Current (returns a fresh Window object)
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            xaml_window_current as usize, xaml_statics_noop as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn xaml_window_current(_this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = rt_new(vt_xaml_window(), K_XAML_WINDOW, Box::into_raw(Box::new(XamlWindowData { title: String::new(), width: 800.0, height: 600.0, content: core::ptr::null_mut(), activated: false, closed: false, island: core::ptr::null_mut(), dcomp_device: core::ptr::null_mut(), hwnd: 0 })) as *mut u8); } 0
}
extern "win64" fn vt_dqc() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dqc_create_on_current_thread as usize, xaml_noop_out as usize, xaml_noop as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- RoGetActivationFactory / RoActivateInstance -----------------------------------
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;

/// Look up a runtime class name; returns (kind, factory vtable) when built in.
fn class_factory(name: &str) -> Option<(u32, *const usize)> {
    match name {
        "Windows.Foundation.Uri" => Some((K_URI_FACTORY, vt_uri_factory())),
        "Windows.Foundation.PropertyValue" => Some((K_PV_STATICS, vt_pv_statics())),
        "Windows.Foundation.Collections.ValueSet" | "Windows.Foundation.Collections.PropertySet" => Some((K_MAP, vt_map())),
        "Windows.Foundation.WwwFormUrlDecoder" => Some((K_DECODER_FACTORY, vt_decoder_factory())),
        "Windows.Storage.StorageFile" => Some((K_STORAGE_STATICS, vt_storage_statics())),
        "Windows.Storage.StorageFolder" => Some((K_STORAGE_STATICS, vt_storage_statics())),
        "Windows.Storage.FileIO" => Some((K_FILEIO_STATICS, vt_fileio_statics())),
        "Windows.ApplicationModel.Package" => Some((K_APP_STATICS, vt_app_statics())),
        "Microsoft.UI.Xaml.Application" => Some((K_WINUI_APP_STATICS, vt_xaml_app_statics())),
        "Microsoft.UI.Xaml.Window" => Some((K_WINUI_WINDOW_STATICS, vt_xaml_window_statics())),
        "Microsoft.UI.Xaml.Controls.TextBlock" => Some((K_XAML_ELEMENT, vt_xaml_element())),
        "Microsoft.UI.Xaml.UIElement" => Some((K_XAML_ELEMENT, vt_xaml_element())),
        "Microsoft.UI.Xaml.Controls.StackPanel" => Some((K_XAML_PANEL, vt_xaml_panel())),
        "Microsoft.UI.Xaml.Controls.Border" => Some((K_XAML_BORDER, vt_xaml_border())),
        "Microsoft.UI.Xaml.Controls.Grid" => Some((K_XAML_GRID, vt_xaml_grid())),
        "Microsoft.UI.Xaml.Controls.Button" => Some((K_XAML_CONTROL, vt_xaml_control())),
        "Microsoft.UI.Xaml.Controls.CheckBox" => Some((K_XAML_CHECK, vt_xaml_check())),
        "Microsoft.UI.Xaml.Controls.RadioButton" => Some((K_XAML_CHECK, vt_xaml_check())),
        "Microsoft.UI.Xaml.Controls.ToggleSwitch" => Some((K_XAML_TOGGLE, vt_xaml_toggle())),
        "Microsoft.UI.Xaml.Controls.TextBox" => Some((K_XAML_TEXTBOX, vt_xaml_textbox())),
        "Microsoft.UI.Xaml.Controls.Slider" => Some((K_XAML_SLIDER, vt_xaml_slider())),
        "Microsoft.UI.Xaml.Controls.ItemsControl" => Some((K_XAML_ITEMS, vt_xaml_items())),
        "Microsoft.UI.Xaml.Controls.ListBox" => Some((K_XAML_ITEMS, vt_xaml_items())),
        "Microsoft.UI.Xaml.Controls.ListView" => Some((K_XAML_ITEMS, vt_xaml_items())),
        "Microsoft.UI.Xaml.Controls.ProgressBar" => Some((K_XAML_PROGRESS, vt_xaml_progress())),
        "Microsoft.UI.Xaml.Controls.ProgressRing" => Some((K_XAML_PROGRESS, vt_xaml_progress())),
        "Microsoft.UI.Xaml.Controls.RelativePanel" => Some((K_XAML_RELATIVE, vt_xaml_relative())),
        "Microsoft.UI.Xaml.Controls.Flyout" => Some((K_XAML_FLYOUT, vt_xaml_flyout())),
        "Microsoft.UI.Xaml.Controls.MenuFlyout" => Some((K_XAML_FLYOUT, vt_xaml_flyout())),
        "Microsoft.UI.Xaml.Controls.RatingControl" => Some((K_XAML_RATING, vt_xaml_rating())),
        "Microsoft.UI.Xaml.Controls.CalendarView" => Some((K_XAML_CALENDAR, vt_xaml_calendar())),
        "Microsoft.UI.Xaml.Controls.CalendarDatePicker" => Some((K_XAML_CALENDAR, vt_xaml_calendar())),
        "Microsoft.UI.Xaml.Controls.Expander" => Some((K_XAML_EXPANDER, vt_xaml_expander())),
        "Microsoft.UI.Xaml.Markup.XamlReader" => Some((K_XAML_READER_STATICS, vt_xaml_reader_statics())),
        "Microsoft.UI.Xaml.Markup.XamlRender" => Some((K_XAML_RENDER_STATICS, vt_xaml_render_statics())),
        "Microsoft.UI.Xaml.ResourceDictionary" => Some((K_XAML_RESOURCE_STATICS, vt_xaml_resource_statics())),
        "Microsoft.UI.Dispatching.DispatcherQueue" => Some((K_DISPATCHER_QUEUE_STATICS, vt_dq_statics())),
        "Microsoft.UI.Dispatching.DispatcherQueueController" => Some((K_UI_DISPATCHER, vt_dqc())),
        _ => None,
    }
}
// P5.9: RoInitialize/RoUninitialize state (real Windows: RoGetActivationFactory
// before RoInitialize fails with CO_E_NOTINITIALIZED 0x800401f0; a second
// RoInitialize with the same type returns S_FALSE (1); a different type
// returns RPC_E_CHANGED_MODE 0x80010106).
static RO_INIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const RO_NONE: u32 = 0;
const RO_MTA: u32 = 1; // RO_INIT_MULTITHREADED
const RO_STA: u32 = 2; // RO_INIT_SINGLETHREADED
pub(crate) extern "win64" fn ro_initialize(init_type: u32) -> i32 {
    let want = match init_type { 0 => RO_MTA, 1 => RO_STA, _ => return 0x8007_0057u32 as i32 };
    if std::env::var_os("WINDULATOR_TRACE_WINRT").is_some() { eprintln!("[winrt] RoInitialize type={}", init_type); }
    let prev = RO_INIT.swap(want, std::sync::atomic::Ordering::SeqCst);
    if prev == want { return 1; } // S_FALSE: already initialized with the same type
    if prev != RO_NONE { RO_INIT.store(prev, std::sync::atomic::Ordering::SeqCst); return 0x8001_0106u32 as i32; }
    0
}
pub(crate) extern "win64" fn ro_uninitialize() { RO_INIT.store(RO_NONE, std::sync::atomic::Ordering::SeqCst); }
pub(crate) extern "win64" fn ro_get_activation_factory(class: *mut c_void, iid: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    // Real Windows 11 order (measured): apartment check first
    // (CO_E_NOTINITIALIZED 0x800401f0, *ppv untouched); then *ppv must be NULL
    // on entry — a non-NULL value is cleared to NULL and E_INVALIDARG
    // (0x80070057) is returned; then the runtime class lookup
    // (REGDB_E_CLASSNOTREG 0x80040154 for unknown classes).
    if std::env::var_os("WINDULATOR_TRACE_WINRT").is_some() { eprintln!("[winrt] RoGetActivationFactory {} ro_init={}", hs_read(class as *mut Hs), RO_INIT.load(std::sync::atomic::Ordering::SeqCst)); }
    if RO_INIT.load(std::sync::atomic::Ordering::SeqCst) == RO_NONE { return 0x8004_01f0u32 as i32; }
    if !unsafe { *out }.is_null() { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    if class.is_null() { return 0x8007_0057u32 as i32; /* E_INVALIDARG */ }
    let name = hs_read(class as *mut Hs);
    let Some((kind, vtbl)) = class_factory(&name) else { return REGDB_E_CLASSNOTREG; };

    // Verify the requested interface matches the factory before creating it.
    let ok = match kind {
        K_URI_FACTORY => guid_eq(iid, &IID_IURI_FACTORY),
        K_PV_STATICS => guid_eq(iid, &IID_IPROPERTY_VALUE_STATICS),
        K_MAP => true, // IMap / IPropertySet / IValueSet — accept the collection iids
        K_DECODER_FACTORY => true,
        K_STORAGE_STATICS => guid_eq(iid, &IID_ISTORAGE_FILE_STATICS) || guid_eq(iid, &IID_ISTORAGE_FOLDER_STATICS),
        K_FILEIO_STATICS => guid_eq(iid, &IID_IFILEIO_STATICS),
        K_APP_STATICS => guid_eq(iid, &IID_IAPPLICATION_STATICS),
        K_WINUI_APP_STATICS | K_WINUI_WINDOW_STATICS | K_DISPATCHER_QUEUE_STATICS | K_UI_DISPATCHER => true,
        K_XAML_ELEMENT | K_XAML_PANEL | K_XAML_BORDER | K_XAML_GRID | K_XAML_CONTROL | K_XAML_READER_STATICS | K_XAML_RENDER_STATICS => true,
        K_XAML_CHECK | K_XAML_TOGGLE => true,
        K_XAML_RESOURCE_STATICS => true,
        _ => false,
    };
    if !ok { return E_NOINTERFACE; }
    let obj = match kind {
        K_MAP => make_map(),
        K_XAML_ELEMENT | K_XAML_PANEL | K_XAML_BORDER | K_XAML_GRID | K_XAML_CONTROL | K_XAML_CHECK | K_XAML_TOGGLE | K_XAML_TEXTBOX | K_XAML_SLIDER | K_XAML_ITEMS | K_XAML_PROGRESS | K_XAML_RELATIVE | K_XAML_FLYOUT | K_XAML_RATING | K_XAML_CALENDAR | K_XAML_EXPANDER => rt_new(vtbl, kind, Box::into_raw(Box::new(XamlElementData { kind: name.rsplit('.').next().unwrap_or("UIElement").to_string(), text: String::new(), width: f64::NAN, height: f64::NAN, children: Vec::new(), desired: (0.0, 0.0), arranged: (0.0, 0.0), binding: None, binding_mode: String::from("OneWay"), binding_prop: String::new(), fields: Vec::new(), row: 0, col: 0, cols: Vec::new(), rows: Vec::new(), cell_w: Vec::new(), cell_h: Vec::new(), horizontal: false, checked: false, template: None, content_template: None, item_fields: Vec::new(), padding: 8.0, margin: 0.0, corner: 0.0, foreground: 0x000000, enabled: true, selected: -1, progress: 0.0, placeholder: String::new(), multiline: false, wrap: false, rel_above: String::new(), rel_below: String::new(), rel_left: String::new(), rel_right: String::new(), rel_align_h: String::new(), rel_align_v: String::new(), flyout_open: false, flyout_placement: String::new(), cal_year: 2026, cal_month: 1, cal_day: 1, expanded: false })) as *mut u8),
        _ => rt_new(vtbl, kind, core::ptr::null_mut()),
    };
    // The factory object itself is returned (refcount 1 owned by the caller).
    unsafe { *out = obj as *mut c_void; }
    0
}
pub(crate) extern "win64" fn ro_activate_instance(class: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    if RO_INIT.load(std::sync::atomic::Ordering::SeqCst) == RO_NONE { if std::env::var_os("WINDULATOR_TRACE_WINRT").is_some() { eprintln!("[winrt] RoActivateInstance no-init"); } unsafe { *out = core::ptr::null_mut(); } return 0x8004_01f0u32 as i32; }
    if class.is_null() { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    let name = hs_read(class as *mut Hs);
    match name.as_str() {
        "Windows.Foundation.Collections.ValueSet" | "Windows.Foundation.Collections.PropertySet" => { unsafe { *out = make_map() as *mut c_void; } 0 }
        "Microsoft.UI.Xaml.Window" => { unsafe { *out = rt_new(vt_xaml_window(), K_XAML_WINDOW, Box::into_raw(Box::new(XamlWindowData { title: String::new(), width: 800.0, height: 600.0, content: core::ptr::null_mut(), activated: false, closed: false, island: core::ptr::null_mut(), dcomp_device: core::ptr::null_mut(), hwnd: 0 })) as *mut u8) as *mut c_void; } 0 }
        "Microsoft.UI.Xaml.Application" => { unsafe { *out = rt_new(vt_xaml_app(), K_XAML_APP, Box::into_raw(Box::new(XamlAppData { start: 0, started: false })) as *mut u8) as *mut c_void; } 0 }
        "Microsoft.UI.Dispatching.DispatcherQueueController" => { unsafe { *out = rt_new(vt_dqc(), K_UI_DISPATCHER, core::ptr::null_mut()) as *mut c_void; } 0 }
        "Windows.Foundation.Uri" => { unsafe { *out = core::ptr::null_mut(); } E_NOINTERFACE } // needs a URI: use the factory
        _ => { unsafe { *out = core::ptr::null_mut(); } REGDB_E_CLASSNOTREG }
    }
}

// ---- MSIX / package identity ---------------------------------------------------------
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
const APPMODEL_ERROR_NO_APPLICATION: i32 = 15703;

fn pkg_family() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_FAMILY").ok().filter(|s| !s.is_empty()) }
fn pkg_full() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_FULL_NAME").ok().filter(|s| !s.is_empty()).or_else(|| pkg_family().map(|f| format!("{f}_1.0.0.0_x64__8wekyb3d8bbwe"))) }
fn pkg_aumid() -> Option<String> { std::env::var("WINDULATOR_AUMID").ok().filter(|s| !s.is_empty()).or_else(|| pkg_full().map(|f| { let n = f.split('_').next().unwrap_or(&f).to_string(); format!("{n}!App") })) }
fn pkg_path() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_PATH").ok().filter(|s| !s.is_empty()) }

/// Shared Win32 length-negotiation for Get*Package*Name (wide strings):
/// len is in characters.  Returns (error, required_chars_including_nul).
fn copy_wide_name(value: Option<&str>, len: *mut u32, buf: *mut u16) -> i32 {
    // Real Windows leaves the caller's capacity untouched when returning
    // APPMODEL_ERROR_NO_PACKAGE (the probe's cap stays 256, not 0).
    let Some(v) = value else { return APPMODEL_ERROR_NO_PACKAGE; };
    let w: Vec<u16> = v.encode_utf16().chain(Some(0)).collect();
    let need = w.len() as u32;
    if len.is_null() { return 87; }
    let cap = unsafe { *len };
    if buf.is_null() || cap < need {
        unsafe { *len = need; }
        return ERROR_INSUFFICIENT_BUFFER;
    }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *len = need; }
    0
}
pub(crate) extern "win64" fn k32_get_current_package_full_name(len: *mut u32, buf: *mut u16) -> i32 {
    copy_wide_name(pkg_full().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_current_package_family_name(len: *mut u32, buf: *mut u16) -> i32 {
    copy_wide_name(pkg_family().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_package_family_name(proc: *mut c_void, len: *mut u32, buf: *mut u16) -> i32 {
    let _ = proc;
    copy_wide_name(pkg_family().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_package_full_name(proc: *mut c_void, len: *mut u32, buf: *mut u16) -> i32 {
    let _ = proc;
    copy_wide_name(pkg_full().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_current_app_user_model_id(len: *mut u32, buf: *mut u16) -> i32 {
    // Real Windows: unpackaged -> APPMODEL_ERROR_NO_APPLICATION (15703), not NO_PACKAGE.
    match pkg_aumid() {
        Some(v) => copy_wide_name(Some(v.as_str()), len, buf),
        None => APPMODEL_ERROR_NO_APPLICATION
    }
}
pub(crate) extern "win64" fn k32_get_current_package_id(len: *mut u32, buf: *mut u8) -> i32 {
    // PACKAGE_ID (x64): Name@0, Publisher@8, Version@16 (8), Architecture@24,
    // ResourceId@32, PublisherId@40 — 7 pointers/qwords (56 bytes).
    let Some(full) = pkg_full() else { return APPMODEL_ERROR_NO_PACKAGE; }; // len untouched (real Windows)
    let fam = pkg_family().unwrap_or_default();
    let parts: Vec<&str> = full.split('_').collect();
    let name = parts.first().copied().unwrap_or("");
    let version = parts.get(1).copied().unwrap_or("1.0.0.0");
    let arch = parts.get(2).copied().unwrap_or("x64");
    let pubid = fam.split_once('_').map(|(_, p)| p).unwrap_or("8wekyb3d8bbwe");
    let publisher = format!("CN={name}");
    let need = 56u32;
    if len.is_null() { return 87; }
    let cap = unsafe { *len };
    if buf.is_null() || cap < need { unsafe { *len = need; } return ERROR_INSUFFICIENT_BUFFER; }
    let mk = |s: &str| -> u64 { let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect(); let p = w.as_ptr(); core::mem::forget(w); p as u64 };
    let arch_id: u32 = match arch { "x64" => 9, "x86" => 0, "arm64" => 12, _ => 9 };
    unsafe {
        core::ptr::write_bytes(buf, 0, need as usize);
        *(buf as *mut u64) = mk(name);
        *(buf.add(8) as *mut u64) = mk(&publisher);
        let vp = buf.add(16) as *mut u16;
        let vn: Vec<u16> = version.encode_utf16().chain(Some(0)).collect();
        for (i, u) in vn.iter().take(4).enumerate() { *vp.add(i) = *u; }
        *(buf.add(24) as *mut u32) = arch_id;
        *(buf.add(32) as *mut u64) = 0; // ResourceId = NULL
        *(buf.add(40) as *mut u64) = mk(pubid);
        *len = need;
    }
    0
}
pub(crate) extern "win64" fn k32_get_package_path_by_full_name(full: *const u16, len: *mut u32, buf: *mut u16) -> i32 {
    if full.is_null() { return 87; }
    let f: String = unsafe { let mut n = 0usize; while *full.add(n) != 0 { n += 1; } String::from_utf16_lossy(core::slice::from_raw_parts(full, n)) };
    // Real Windows: an empty/unknown full name returns ERROR_MORE_DATA (234) with len untouched.
    // P6.1: leave the caller's buffer empty-terminated (probe/callers print it as a string).
    if f.is_empty() {
        if !buf.is_null() && !len.is_null() && unsafe { *len } > 0 { unsafe { *buf = 0; } }
        return 234;
    }
    let cur = pkg_full().unwrap_or_default();
    let path = if !cur.is_empty() && cur.eq_ignore_ascii_case(&f) { pkg_path() } else { None };
    copy_wide_name(path.as_deref(), len, buf)
}
/// AppPolicyGetWindowingModel(processToken, *policy): Win32 app = 0 (AppModel_Win32).
pub(crate) extern "win64" fn k32_app_policy_get_windowing_model(tok: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() { return 87; }
    // Real Windows: a NULL token is invalid (ERROR_INVALID_PARAMETER 87); with
    // the current process token an unpackaged app reports AppModel_Win32 (0)
    // and a packaged app AppModel_Core (1).
    if tok.is_null() { return 87; }
    unsafe { *out = if pkg_family().is_some() { 1 } else { 0 }; }
    0
}
pub(crate) extern "win64" fn k32_app_policy_get_lifecycle(_tok: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() { return 87; }
    unsafe { *out = if pkg_family().is_some() { 2 /* ProcessLifecycle_ProcessInWoW64? */ } else { 0 } };
    0
}
