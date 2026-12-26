#!/usr/bin/env bash
# M8: PE resource directory (STRINGTABLE/ICON/BITMAP) via LoadStringW/
# LoadIconW/LoadBitmapW/FindResourceW, and PE TLS directory (TLS callback runs
# before entry, __declspec(thread) variable is per-thread, callback runs on
# CreateThread).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
RC="${RC:-x86_64-w64-mingw32-windres}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/res.rc" <<'RC'
#include <windows.h>
STRINGTABLE
BEGIN
  100 "hello resource"
  101 "second string"
END
101 ICON "app.ico"
102 BITMAP "app.bmp"
RC
# 16x16 32bpp icon: ICONDIR + ICONDIRENTRY + BITMAPINFOHEADER + XOR + AND
python3 - "$OUT/app.ico" <<'PY'
import struct, sys
w=h=16
xor=bytes([0x20,0x40,0x80,0xff])*(w*h)
andm=bytes([0]*(w*h//8))
hdr=struct.pack('<IiiHHIIiiII',40,w,h*2,1,32,0,len(xor),0,0,0,0)
img=hdr+xor+andm
icondir=struct.pack('<HHH',0,1,1)+struct.pack('<BBBBHHII',w,h,0,0,1,32,len(img),22)
open(sys.argv[1],'wb').write(icondir+img)
PY
python3 - "$OUT/app.bmp" <<'PY'
import struct, sys
w=h=8
# BITMAPINFOHEADER (no file header in RT_BITMAP resources) + 2x2 palette + pixels
hdr=struct.pack('<IiiHHIIiiII',40,w,h,1,1,0,(w*h+3)//4*4,0,0,2,0)
pal=struct.pack('<II',0,0x00ff0000)  # RGBQUAD for 1bpp
data=bytes([0xaa,0x55,0xaa,0x55,0xaa,0x55,0xaa,0x55])
open(sys.argv[1],'wb').write(hdr+pal+data)
PY
"$RC" -I "$OUT" "$OUT/res.rc" -O coff -o "$OUT/res.o"

cat > "$OUT/main.c" <<'C'
#include <stdio.h>
#include <windows.h>

static volatile int tls_events = 0;
__declspec(thread) int tls_var = 77;

static void NTAPI tls_cb(PVOID h, DWORD reason, PVOID reserved) {
    (void)h; (void)reserved;
    tls_events = tls_events * 10 + (int)reason;
}
#ifdef _WIN64
__attribute__((section(".CRT$XLB"))) PIMAGE_TLS_CALLBACK p_tls_cb = tls_cb;
#endif

static DWORD WINAPI worker(LPVOID p) {
    (void)p;
    int before = tls_var;
    tls_var = 5;
    printf("worker tls before=%d after=%d\n", before, tls_var);
    return 0;
}

int main(void) {
    wchar_t buf[64];
    int n = LoadStringW(GetModuleHandleW(NULL), 100, buf, 64);
    printf("str100 n=%d text=%ls\n", n, buf);
    n = LoadStringW(GetModuleHandleW(NULL), 101, buf, 64);
    printf("str101 n=%d text=%ls\n", n, buf);
    n = LoadStringW(GetModuleHandleW(NULL), 999, buf, 64);
    printf("str999 n=%d\n", n);

    HICON ico = LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(101));
    printf("icon=%d\n", ico != NULL);
    HBITMAP bmp = LoadBitmapW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(102));
    printf("bitmap=%d\n", bmp != NULL);
    HRSRC hr = FindResourceW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(101), (LPCWSTR)RT_GROUP_ICON);
    DWORD sz = hr ? SizeofResource(GetModuleHandleW(NULL), hr) : 0;
    printf("find=%d size=%lu\n", hr != NULL, (unsigned long)sz);

    printf("tls main before=%d events=%d\n", tls_var, tls_events);
    tls_var = 99;
    HANDLE th = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    WaitForSingleObject(th, 5000);
    CloseHandle(th);
    printf("tls main after=%d\n", tls_var);
    return 0;
}
C
CLANGX="${CLANGX:-clang}"
"$CLANGX" --target=x86_64-w64-windows-gnu -fms-extensions -O1 "$OUT/main.c" "$OUT/res.o" -o "$OUT/main.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/main.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- rsrc_tls"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^str100 n=14 text=hello resource$' || ok=0
echo "$out" | grep -q '^str101 n=13 text=second string$' || ok=0
echo "$out" | grep -q '^str999 n=0$' || ok=0
echo "$out" | grep -q '^icon=1$' || ok=0
echo "$out" | grep -q '^bitmap=1$' || ok=0
echo "$out" | grep -q '^find=1 size=[1-9]' || ok=0
echo "$out" | grep -q '^tls main before=77 events=1$' || ok=0
echo "$out" | grep -q '^worker tls before=77 after=5$' || ok=0
echo "$out" | grep -q '^tls main after=99$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M8_RSRC_TLS_PASS"; else echo "PHASE_M8_RSRC_TLS_FAIL"; exit 1; fi
