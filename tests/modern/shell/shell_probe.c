/* P3.4 modern shell probe: IFileOpenDialog (scripted click selects a file,
 * OK confirms -> IShellItem display name); Shell_NotifyIconW tray add/modify/
 * delete; DoDragDrop with a fake IDropTarget receiving the IDataObject
 * (CF_HDROP + CF_UNICODETEXT); IShellLinkW roundtrip (.lnk Save/Load);
 * SHCreateItemFromParsingName; SHGetFileInfoW attributes. */
#include <windows.h>
#include <shlobj.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <stdio.h>
#include <string.h>

static int drag_enter_calls = 0, drag_drop_calls = 0;
static char drop_files[256];
static HRESULT STDMETHODCALLTYPE dt_qi(void *this_, REFIID riid, void **ppv) { (void)this_; (void)riid; *ppv = this_; return S_OK; }
static ULONG STDMETHODCALLTYPE dt_addref(void *this_) { (void)this_; return 2; }
static ULONG STDMETHODCALLTYPE dt_release(void *this_) { (void)this_; return 1; }
static HRESULT STDMETHODCALLTYPE dt_enter(void *this_, IDataObject *data, DWORD keys, POINTL pt, DWORD *effect) {
    (void)this_; (void)keys; (void)pt;
    drag_enter_calls++;
    /* ask the data object for CF_HDROP */
    FORMATETC fe; memset(&fe, 0, sizeof fe); fe.cfFormat = CF_HDROP; fe.dwAspect = DVASPECT_CONTENT; fe.lindex = -1; fe.tymed = TYMED_HGLOBAL;
    STGMEDIUM stg; memset(&stg, 0, sizeof stg);
    HRESULT hr = data->lpVtbl->GetData(data, &fe, &stg);
    if (hr == S_OK) {
        DROPFILES *df = (DROPFILES*)stg.hGlobal;
        wchar_t *files = (wchar_t*)((char*)df + df->pFiles);
        WideCharToMultiByte(CP_ACP, 0, files, -1, drop_files, sizeof drop_files, NULL, NULL);
        *effect = DROPEFFECT_COPY;
        return S_OK;
    }
    *effect = DROPEFFECT_NONE;
    return E_FAIL;
}
static HRESULT STDMETHODCALLTYPE dt_over(void *this_, DWORD keys, POINTL pt, DWORD *effect) { (void)this_; (void)keys; (void)pt; *effect = DROPEFFECT_COPY; return S_OK; }
static HRESULT STDMETHODCALLTYPE dt_leave(void *this_) { (void)this_; return S_OK; }
static HRESULT STDMETHODCALLTYPE dt_drop(void *this_, IDataObject *data, DWORD keys, POINTL pt, DWORD *effect) {
    (void)this_; (void)data; (void)keys; (void)pt; drag_drop_calls++; *effect = DROPEFFECT_COPY; return S_OK;
}
static struct { void *qi,*ar,*rel,*enter,*over,*leave,*drop; } g_dt_vt;
static struct { void *vt; } g_dt = { &g_dt_vt };

/* tiny IDataObject for the drag source */
static HRESULT STDMETHODCALLTYPE src_qi(void *this_, REFIID riid, void **ppv) { (void)riid; *ppv = this_; return S_OK; }
static ULONG STDMETHODCALLTYPE src_addref(void *this_) { (void)this_; return 2; }
static ULONG STDMETHODCALLTYPE src_release(void *this_) { (void)this_; return 1; }
static char g_hdrop_buf[512];
static HRESULT STDMETHODCALLTYPE src_getdata(void *this_, FORMATETC *fe, STGMEDIUM *stg) {
    (void)this_;
    if (!(fe->cfFormat == CF_HDROP || fe->cfFormat == CF_UNICODETEXT)) return DV_E_FORMATETC;
    memset(stg, 0, sizeof *stg);
    stg->tymed = TYMED_HGLOBAL;
    stg->hGlobal = g_hdrop_buf;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE src_query(void *this_, FORMATETC *fe) { (void)this_; (void)fe; return S_OK; }
static struct { void *qi,*ar,*rel,*getdata,*getdatahere,*query,*canon,*setdata,*enumm,*adv,*unadv,*enumadv; } g_src_vt;
static struct { void *vt; } g_src = { &g_src_vt };

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitialize(NULL);
    /* --- IFileOpenDialog --- */
    IFileOpenDialog *dlg = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void**)&dlg);
    printf("filedlg create=%08lx ok=%d\n", (unsigned long)hr, dlg != NULL);
    if (dlg) {
        dlg->lpVtbl->SetTitle(dlg, L"Open a file");
        COMDLG_FILTERSPEC types[1] = { { L"Text files", L"*.txt" } };
        dlg->lpVtbl->SetFileTypes(dlg, 1, types);
        DWORD opts = 0; dlg->lpVtbl->GetOptions(dlg, &opts);
        HRESULT hs = dlg->lpVtbl->Show(dlg, NULL);
        IShellItem *item = NULL;
        HRESULT hg = dlg->lpVtbl->GetResult(dlg, &item);
        wchar_t *name = NULL;
        if (item) item->lpVtbl->GetDisplayName(item, SIGDN_FILESYSPATH, &name);
        printf("filedlg show=%08lx result=%08lx name=%ls\n", (unsigned long)hs, (unsigned long)hg, name ? name : L"");
        IShellItemArray *arr = NULL;
        HRESULT ha = dlg->lpVtbl->GetResults(dlg, &arr);
        DWORD n = 0; if (arr) arr->lpVtbl->GetCount(arr, &n);
        printf("filedlg results=%08lx count=%lu\n", (unsigned long)ha, (unsigned long)n);
        dlg->lpVtbl->Release(dlg);
    }
    /* --- Shell_NotifyIconW --- */
    NOTIFYICONDATAW nid; memset(&nid, 0, sizeof nid);
    nid.cbSize = sizeof nid; nid.hWnd = (HWND)0x1234; nid.uID = 7;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP; nid.uCallbackMessage = 0x8001; nid.hIcon = (HICON)0x99;
    wcscpy(nid.szTip, L"Windulator tray");
    BOOL a1 = Shell_NotifyIconW(NIM_ADD, &nid);
    wcscpy(nid.szTip, L"Updated tip");
    BOOL a2 = Shell_NotifyIconW(NIM_MODIFY, &nid);
    BOOL a3 = Shell_NotifyIconW(NIM_DELETE, &nid);
    printf("tray add=%d mod=%d del=%d\n", a1, a2, a3);
    /* --- DoDragDrop with fake drop target --- */
    g_dt_vt.qi = dt_qi; g_dt_vt.ar = dt_addref; g_dt_vt.rel = dt_release; g_dt_vt.enter = dt_enter; g_dt_vt.over = dt_over; g_dt_vt.leave = dt_leave; g_dt_vt.drop = dt_drop;
    g_src_vt.qi = src_qi; g_src_vt.ar = src_addref; g_src_vt.rel = src_release; g_src_vt.getdata = src_getdata; g_src_vt.query = src_query;
    /* DROPFILES with C:\Users\user\Documents\dropped.txt */
    memset(g_hdrop_buf, 0, sizeof g_hdrop_buf);
    DROPFILES *df = (DROPFILES*)g_hdrop_buf; df->pFiles = sizeof(DROPFILES); df->fWide = TRUE;
    wcscpy((wchar_t*)(g_hdrop_buf + sizeof(DROPFILES)), L"C:\\Users\\user\\Documents\\dropped.txt");
    DWORD eff = 0;
    HRESULT hd = DoDragDrop((IDataObject*)&g_src, (IDropTarget*)&g_dt, DROPEFFECT_COPY | DROPEFFECT_MOVE, &eff);
    printf("dnd hr=%08lx enter=%d drop=%d eff=%lu files=%s\n", (unsigned long)hd, drag_enter_calls, drag_drop_calls, (unsigned long)eff, drop_files);
    /* --- IShellLinkW roundtrip --- */
    IShellLinkW *sl = NULL;
    hr = CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void**)&sl);
    printf("shelllink create=%08lx ok=%d\n", (unsigned long)hr, sl != NULL);
    if (sl) {
        sl->lpVtbl->SetPath(sl, L"C:\\Apps\\demo.exe");
        sl->lpVtbl->SetArguments(sl, L"--flag 42");
        sl->lpVtbl->SetWorkingDirectory(sl, L"C:\\Apps");
        sl->lpVtbl->SetDescription(sl, L"Demo shortcut");
        IPersistFile *pf = NULL;
        HRESULT hq = sl->lpVtbl->QueryInterface(sl, &IID_IPersistFile, (void**)&pf);
        HRESULT hsave = pf ? pf->lpVtbl->Save(pf, L"C:\\Users\\user\\Documents\\demo.lnk", TRUE) : E_FAIL;
        printf("shelllink save=%08lx qi=%08lx\n", (unsigned long)hsave, (unsigned long)hq);
        if (pf) pf->lpVtbl->Release(pf);
        IShellLinkW *sl2 = NULL; CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void**)&sl2);
        IPersistFile *pf2 = NULL;
        HRESULT hload = E_FAIL;
        if (sl2) { sl2->lpVtbl->QueryInterface(sl2, &IID_IPersistFile, (void**)&pf2); if (pf2) hload = pf2->lpVtbl->Load(pf2, L"C:\\Users\\user\\Documents\\demo.lnk", STGM_READ); }
        wchar_t p[256] = L"", args[128] = L"", wd[128] = L""; int show = 0;
        if (sl2) { sl2->lpVtbl->GetPath(sl2, p, 256, NULL, 0); sl2->lpVtbl->GetArguments(sl2, args, 128); sl2->lpVtbl->GetWorkingDirectory(sl2, wd, 128); sl2->lpVtbl->GetShowCmd(sl2, &show); }
        printf("shelllink load=%08lx path=%ls args=%ls wd=%ls show=%d\n", (unsigned long)hload, p, args, wd, show);
        if (pf2) pf2->lpVtbl->Release(pf2);
        if (sl2) sl2->lpVtbl->Release(sl2);
        sl->lpVtbl->Release(sl);
    }
    /* --- SHCreateItemFromParsingName + SHGetFileInfoW --- */
    IShellItem *it = NULL;
    HRESULT hc = SHCreateItemFromParsingName(L"C:\\Users\\user\\Documents\\alpha.txt", NULL, &IID_IShellItem, (void**)&it);
    wchar_t *dn = NULL; if (it) it->lpVtbl->GetDisplayName(it, SIGDN_FILESYSPATH, &dn);
    printf("parsing name=%08lx ok=%d name=%ls\n", (unsigned long)hc, it != NULL, dn ? dn : L"");
    SHFILEINFOW sfi; memset(&sfi, 0, sizeof sfi);
    DWORD_PTR fi = SHGetFileInfoW(L"C:\\Users\\user\\Documents\\alpha.txt", 0, &sfi, sizeof sfi, SHGFI_ATTRIBUTES);
    printf("shgetfileinfo=%d attrs=%08lx\n", fi != 0, (unsigned long)sfi.dwAttributes);
    return 0;
}
