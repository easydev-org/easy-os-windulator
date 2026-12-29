#!/usr/bin/env bash
# M5 GUI test: a real mingw-w64 Win32 "hello window" program with a class, a
# top-level window, a Button child, a menu, GDI text/rectangle drawing in
# WM_PAINT, a timer, and a synthetic click on the button delivered through the
# message queue.  Runs headless: the window manager composites into a 1024x768
# software framebuffer written as PPM (WINDULATOR_FRAMEBUFFER).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/hello_wnd.c" <<'C'
#include <windows.h>
#include <stdio.h>
static int clicked = 0, painted = 0, timed = 0;
static HWND g_btn;
static LRESULT CALLBACK WndProc(HWND h, UINT m, WPARAM w, LPARAM l) {
    switch (m) {
    case WM_CREATE:
        g_btn = CreateWindowExW(0, L"BUTTON", L"Click Me", WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON,
                                20, 60, 120, 32, h, (HMENU)101, NULL, NULL);
        return 0;
    case WM_TIMER:
        timed++;
        return 0;
    case WM_COMMAND:
        if (LOWORD(w) == 101) clicked++;
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT ps; HDC dc = BeginPaint(h, &ps);
        RECT rc; GetClientRect(h, &rc);
        HBRUSH br = CreateSolidBrush(RGB(240, 240, 255));
        FillRect(dc, &rc, br);
        DeleteObject(br);
        SetTextColor(dc, RGB(200, 20, 20));
        SetBkMode(dc, TRANSPARENT);
        TextOutW(dc, 24, 16, L"Hello Windulator", 16);
        HPEN pen = CreatePen(PS_SOLID, 2, RGB(20, 20, 200));
        HGDIOBJ old = SelectObject(dc, pen);
        Rectangle(dc, 200, 10, 320, 40);
        SelectObject(dc, old);
        DeleteObject(pen);
        painted++;
        EndPaint(h, &ps);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}
int main(void) {
    WNDCLASSEXW wc = { sizeof(wc) };
    wc.lpfnWndProc = WndProc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"HelloWind";
    wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    if (!RegisterClassExW(&wc)) { printf("RegisterClass failed\n"); return 1; }
    HWND h = CreateWindowExW(0, L"HelloWind", L"Windulator Hello", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                             100, 80, 420, 200, NULL, NULL, wc.hInstance, NULL);
    if (!h) { printf("CreateWindow failed\n"); return 2; }
    // menu attached to the window
    HMENU menu = CreateMenu();
    AppendMenuW(menu, MF_STRING, 201, L"File");
    SetMenu(h, menu);
    SetTimer(h, 7, 10, NULL);
    ShowWindow(h, SW_SHOW);
    UpdateWindow(h);
    MSG msg;
    int loops = 0;
    while (GetMessageW(&msg, NULL, 0, 0)) {
        if (msg.message == WM_QUIT) break;
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if (++loops > 500) break;
    }
    printf("painted=%d clicked=%d timed=%d btn=%s\n", painted, clicked, timed,
           g_btn ? "yes" : "no");
    char buf[64];
    GetWindowTextW(h, (LPWSTR)buf, 32);
    wprintf(L"title=%ls\n", (LPWSTR)buf);
    DestroyWindow(h);
    return 0;
}
C
"$CC" -O1 "$OUT/hello_wnd.c" -o "$OUT/hello_wnd.exe" -lgdi32 -luser32 -lcomctl32

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

rm -f $WTMP/windulator_gui.ppm
out="$(WINDULATOR_FRAMEBUFFER=$WTMP/windulator_gui.ppm WINDULATOR_INPUT=$'timer\nclick:160,150\nquit' "$RT" "$OUT/hello_wnd.exe" 2>/dev/null || true)"
echo "$out"
ok=1
echo "$out" | grep -q '^painted=.* clicked=1 timed=.* btn=yes$' || ok=0
echo "$out" | grep -q '^title=Windulator Hello$' || ok=0
if [ -f $WTMP/windulator_gui.ppm ]; then
  head -c 15 $WTMP/windulator_gui.ppm | grep -q '^P6' || ok=0
  sz=$(stat -c %s $WTMP/windulator_gui.ppm)
  [ "$sz" -gt 100000 ] || ok=0
  echo "framebuffer: $(head -c 15 $WTMP/windulator_gui.ppm | tr '\n' ' ') size=$sz"
else
  echo "framebuffer missing"; ok=0
fi
if [ "$ok" -eq 1 ]; then echo "PHASE_M5_GUI_PASS"; else echo "PHASE_M5_GUI_FAIL"; exit 1; fi
