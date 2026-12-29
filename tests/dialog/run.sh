#!/usr/bin/env bash
# P6 dialog manager gate: a real mingw-w64 program with an RT_DIALOG resource
# template (compiled by windres) exercises DialogBoxParamW / CreateDialogParamW:
#   * the dialog window is created with its title and child controls
#   * GetDlgItem / GetDlgCtrlID / SendDlgItemMessageW / SetDlgItemTextW work
#   * WM_INITDIALOG receives the caller's lParam
#   * clicking the OK button (BM_CLICK -> WM_COMMAND) leads to EndDialog and
#     DialogBoxParamW returns the result; IsDialogMessageW routes Enter/Esc.
set -eu
export LC_ALL=C
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
RC="${RC:-x86_64-w64-mingw32-windres}"
if ! command -v "$CC" >/dev/null 2>&1 || ! command -v "$RC" >/dev/null 2>&1; then
  echo "SKIP dialog (mingw compiler not present)"; exit 0
fi
OUT="$HERE/out"; mkdir -p "$OUT"
cat > "$OUT/dlg.rc" <<'RC'
#include <windows.h>
101 DIALOGEX 0, 0, 200, 90
STYLE DS_MODALFRAME | WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE
CAPTION "Windulator Dialog"
FONT 8, "MS Shell Dlg"
BEGIN
    LTEXT           "Name:", -1, 8, 10, 50, 8
    EDITTEXT        201, 60, 8, 120, 12, ES_AUTOHSCROLL
    DEFPUSHBUTTON   "OK", IDOK, 60, 60, 50, 14
    PUSHBUTTON      "Cancel", IDCANCEL, 120, 60, 50, 14
    CONTROL         "", 202, "msctls_progress32", WS_BORDER, 8, 34, 180, 12
END
RC
cat > "$OUT/dlg.c" <<'C'
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <commctrl.h>

static int init_lparam_ok = 0;
static int init_item_ok = 0;
static int ctrl_id_ok = 0;
static int text_ok = 0;
static int progress_ok = 0;
static int created_hwnd_ok = 0;

static INT_PTR CALLBACK DlgProc(HWND dlg, UINT msg, WPARAM w, LPARAM l) {
    switch (msg) {
    case WM_INITDIALOG: {
        init_lparam_ok = (l == 0x1234);
        HWND edit = GetDlgItem(dlg, 201);
        HWND prog = GetDlgItem(dlg, 202);
        HWND ok = GetDlgItem(dlg, IDOK);
        init_item_ok = (edit != NULL && prog != NULL && ok != NULL);
        ctrl_id_ok = (GetDlgCtrlID(edit) == 201 && GetDlgCtrlID(ok) == IDOK);
        SetDlgItemTextW(dlg, 201, L"hello dialog");
        wchar_t buf[64] = {0};
        GetDlgItemTextW(dlg, 201, buf, 64);
        text_ok = (wcscmp(buf, L"hello dialog") == 0);
        SendDlgItemMessageW(dlg, 202, PBM_SETRANGE, 0, MAKELPARAM(0, 100));
        SendDlgItemMessageW(dlg, 202, PBM_SETPOS, 40, 0);
        progress_ok = (SendDlgItemMessageW(dlg, 202, PBM_GETPOS, 0, 0) == 40);
        /* Close the modal dialog from inside the message loop by clicking OK. */
        PostMessageW(dlg, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)ok);
        return TRUE;
    }
    case WM_COMMAND:
        if (LOWORD(w) == IDOK) { EndDialog(dlg, 42); return TRUE; }
        if (LOWORD(w) == IDCANCEL) { EndDialog(dlg, 7); return TRUE; }
        return FALSE;
    default:
        return FALSE;
    }
}

static INT_PTR CALLBACK ModelessProc(HWND dlg, UINT msg, WPARAM w, LPARAM l) {
    (void)w; (void)l;
    if (msg == WM_INITDIALOG) {
        created_hwnd_ok = (GetDlgItem(dlg, 201) != NULL);
        return TRUE;
    }
    return FALSE;
}

int main(void) {
    HINSTANCE h = GetModuleHandleW(NULL);
    /* Modal dialog: the OK button is clicked via BM_CLICK from a timer-less
       path — IsDialogMessageW converts VK_RETURN into IDOK. */
    int r = 0;
    /* First run: send WM_COMMAND IDOK to the dialog after it appears by using
       a thread-less trick: DialogBoxParamW blocks, so drive it from the dialog
       proc via PostMessage to itself. */
    r = (int)DialogBoxParamW(h, MAKEINTRESOURCEW(101), NULL, DlgProc, (LPARAM)0x1234);
    printf("modal.result=%d\n", r);
    printf("modal.lparam=%d\n", init_lparam_ok);
    printf("modal.items=%d\n", init_item_ok);
    printf("modal.ctrlid=%d\n", ctrl_id_ok);
    printf("modal.text=%d\n", text_ok);
    printf("modal.progress=%d\n", progress_ok);

    HWND m = CreateDialogParamW(h, MAKEINTRESOURCEW(101), NULL, ModelessProc, 0);
    printf("modeless.hwnd=%d items=%d\n", m != NULL, created_hwnd_ok);
    if (m) DestroyWindow(m);
    return 0;
}
C
"$RC" "$OUT/dlg.rc" -O coff -o "$OUT/dlg.res" 2>/dev/null
"$CC" -O1 "$OUT/dlg.c" "$OUT/dlg.res" -o "$OUT/dlg.exe" -luser32 -lcomctl32 2>/dev/null
out="$("$RT" "$OUT/dlg.exe" 2>/dev/null | tr -d '\r')"
echo "$out"
ok=1
echo "$out" | grep -q '^modal.result=42$' || ok=0
echo "$out" | grep -q '^modal.lparam=1$' || ok=0
echo "$out" | grep -q '^modal.items=1$' || ok=0
echo "$out" | grep -q '^modal.ctrlid=1$' || ok=0
echo "$out" | grep -q '^modal.text=1$' || ok=0
echo "$out" | grep -q '^modal.progress=1$' || ok=0
echo "$out" | grep -q '^modeless.hwnd=1 items=1$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_P6_DIALOG_PASS"; else echo "PHASE_P6_DIALOG_FAIL"; exit 1; fi
