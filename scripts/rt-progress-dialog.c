/* RustyTree seam: IProgressDialog without the dialog window.
   SHFileOperation creates CLSID_ProgressDialog for copy/move
   progress. Unregistered in the LiberNT seed it returned
   80040154 and aborted the file op (shell32:shlfileop 1241).
   Registered to LiberNT shell32 (its own registration script)
   the real dialog creation crashes the host process rc=139
   after shlfileop.c:1227, shell running or not (proven runs
   2026-12-21). Progress UI is not the file operation: this
   RustyTree-owned class answers the IProgressDialog contract
   honestly for a no-progress surface -- start/stop/title/line/
   progress accepted, HasUserCancelled FALSE -- and shell32
   does the real copy/move/delete itself. No fake file result.
   When LiberNT dialog paint stops crashing the host, point
   the CLSID back at shell32.dll and delete this seam. */
#include <windows.h>
#include <objbase.h>
static const IID IID_RTUnknown =
  {0x00000000,0x0000,0x0000,{0xC0,0x00,0x00,0x00,0x00,0x00,0x00,0x46}};
static const IID IID_RTClassFactory =
  {0x00000001,0x0000,0x0000,{0xC0,0x00,0x00,0x00,0x00,0x00,0x00,0x46}};

static const CLSID CLSID_RTProgress =
  {0xF8383852,0xFCD3,0x11D1,{0xA6,0xB9,0x00,0x60,0x97,0xDF,0x5B,0xD4}};
static const IID IID_RTOperationsProgressDialog =
  {0x0C9FB851,0xE5C9,0x43EB,{0xA3,0x70,0xF0,0x67,0x7B,0x13,0x87,0x4C}};
static const IID IID_RTProgressDialog =
  {0xEBBC7C04,0x315E,0x11D2,{0xB6,0x2F,0x00,0x60,0x97,0xDF,0x5B,0xD4}};

typedef struct { const void *vtbl; LONG ref; } Obj;
static const void *ops_vtbl[];

static HRESULT WINAPI qi(Obj *o, REFIID riid, void **ppv)
{
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    { char buf[128]; wsprintfA(buf,
        "rt-progress: QI {%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x}\n",
        riid->Data1, riid->Data2, riid->Data3, riid->Data4[0],
        riid->Data4[1], riid->Data4[2], riid->Data4[3], riid->Data4[4],
        riid->Data4[5], riid->Data4[6], riid->Data4[7]);
      OutputDebugStringA(buf); }
    if (IsEqualGUID(riid, &IID_RTOperationsProgressDialog)) {
        Obj *sub = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(*sub));
        if (!sub) return E_OUTOFMEMORY;
        sub->vtbl = ops_vtbl; sub->ref = 1; *ppv = sub; return S_OK;
    }
    if (IsEqualGUID(riid, &IID_RTUnknown) ||
        IsEqualGUID(riid, &IID_RTProgressDialog)) {
        *ppv = o; InterlockedIncrement(&o->ref); return S_OK;
    }
    return E_NOINTERFACE;
}
static ULONG WINAPI addref(Obj *o) { return InterlockedIncrement(&o->ref); }
static ULONG WINAPI release(Obj *o)
{
    LONG r = InterlockedDecrement(&o->ref);
    if (!r) HeapFree(GetProcessHeap(), 0, o);
    return r;
}
static HRESULT WINAPI ok(void) { return S_OK; }
static BOOL WINAPI not_cancelled(Obj *o) { (void)o; return FALSE; }

/* IProgressDialog vtable order (shlobj.h): IUnknown x3,
   StartProgressDialog, StopProgressDialog, SetTitle,
   SetAnimation, HasUserCancelled, SetProgress, SetProgress64,
   SetLine, SetCancelMsg, Timer. All S_OK no-ops except
   HasUserCancelled. Extra args ignored by caller cleanup. */
static const void *progress_vtbl[] = {
    qi, addref, release,
    ok, ok, ok, ok, not_cancelled, ok, ok, ok, ok, ok
};

/* IOperationsProgressDialog: shell32 QIs this off the
   progress object (proven log QI {0c9fb851-...}); E_NOINTERFACE
   aborted the copy 80004002. Vtable: Start, Stop, SetOperation,
   SetMode, UpdateProgress, UpdateLocations, ResetTimer,
   PauseTimer, ResumeTimer, GetMilliseconds, GetOperationStatus. */
static HRESULT WINAPI get_ms(Obj *o, ULONGLONG *elapsed, ULONGLONG *remaining)
{ (void)o; if (elapsed) *elapsed = 0; if (remaining) *remaining = 0; return S_OK; }
static HRESULT WINAPI get_status(Obj *o, DWORD *status)
{ (void)o; if (status) *status = 1; /* PDOPS_RUNNING */ return S_OK; }
static const void *ops_vtbl[] = {
    qi, addref, release,
    ok, ok, ok, ok, ok, ok, ok, ok, ok, get_ms, get_status
};

/* IClassFactory */
static HRESULT WINAPI factory_qi(Obj *o, REFIID riid, void **ppv)
{
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    if (IsEqualGUID(riid, &IID_RTUnknown) ||
        IsEqualGUID(riid, &IID_RTClassFactory)) {
        *ppv = o; return S_OK;
    }
    return E_NOINTERFACE;
}
static ULONG WINAPI factory_ref(Obj *o) { (void)o; return 2; }
static HRESULT WINAPI factory_create(Obj *o, IUnknown *outer,
                                     REFIID riid, void **ppv)
{
    Obj *obj;
    (void)o;
    if (outer) return CLASS_E_NOAGGREGATION;
    obj = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof(*obj));
    if (!obj) return E_OUTOFMEMORY;
    obj->vtbl = progress_vtbl; obj->ref = 1;
    if (FAILED(qi(obj, riid, ppv))) { release(obj); return E_NOINTERFACE; }
    release(obj);
    OutputDebugStringA("rt-progress: IProgressDialog created (no-progress seam)\n");
    return S_OK;
}
static HRESULT WINAPI factory_lock(Obj *o, BOOL lock)
{ (void)o; (void)lock; return S_OK; }
static const void *factory_vtbl[] = {
    factory_qi, factory_ref, factory_ref,
    factory_create, factory_lock
};
static Obj factory = { factory_vtbl, 1 };

HRESULT WINAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, void **ppv)
{
    if (!IsEqualGUID(rclsid, &CLSID_RTProgress))
        return CLASS_E_CLASSNOTAVAILABLE;
    return factory_qi(&factory, riid, ppv);
}
HRESULT WINAPI DllCanUnloadNow(void) { return S_FALSE; }
BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID reserved)
{ (void)h; (void)reason; (void)reserved; return TRUE; }
