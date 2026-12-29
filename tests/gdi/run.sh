#!/usr/bin/env bash
# M11: GDI bitmap objects — CreateCompatibleBitmap + CreateCompatibleDC +
# SelectObject + BitBlt, CreateDIBSection with direct pixel buffer, GetDIBits
# readback, SRCINVERT/WHITENESS ROPs, TrueType TextOutW + GetTextExtentPoint32W.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/gdi.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>

int main(void) {
    HDC screen = GetDC(NULL);
    HDC mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 32, 16);
    HGDIOBJ old = SelectObject(mem, bm);
    HBRUSH red = CreateSolidBrush(RGB(255, 0, 0));
    RECT rc = {0, 0, 32, 16};
    FillRect(mem, &rc, red);
    DeleteObject(red);
    // Read the bitmap back through a second DC + GetDIBits.
    BITMAPINFO bi; memset(&bi, 0, sizeof(bi));
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth = 32;
    bi.bmiHeader.biHeight = -16;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    unsigned char px[32 * 16 * 4];
    memset(px, 0, sizeof(px));
    SelectObject(mem, old);
    int lines = GetDIBits(mem, bm, 0, 16, px, &bi, DIB_RGB_COLORS);
    // 32bpp DIB is BGRA: red -> 0,0,255
    printf("compat lines=%d px0=%u,%u,%u\n", lines, px[0], px[1], px[2]);

    // CreateDIBSection with a writable pixel buffer.
    void *bits = NULL;
    BITMAPINFO bi2; memset(&bi2, 0, sizeof(bi2));
    bi2.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi2.bmiHeader.biWidth = 8; bi2.bmiHeader.biHeight = -8;
    bi2.bmiHeader.biPlanes = 1; bi2.bmiHeader.biBitCount = 32; bi2.bmiHeader.biCompression = BI_RGB;
    HBITMAP dib = CreateDIBSection(mem, &bi2, DIB_RGB_COLORS, &bits, NULL, 0);
    printf("dib=%d bits=%d\n", dib != NULL, bits != NULL);
    unsigned char *p = (unsigned char *)bits;
    for (int i = 0; i < 8 * 8; i++) { p[i*4+0] = 0x00; p[i*4+1] = 0xff; p[i*4+2] = 0x00; p[i*4+3] = 0xff; } // green in BGRA
    SelectObject(mem, dib);
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255));
    RECT r2 = {0, 0, 4, 4};
    FillRect(mem, &r2, blue);
    DeleteObject(blue);
    SelectObject(mem, old);
    // GetDIBits reads from bitmap object's internal pixel copy.
    unsigned char out[8 * 8 * 4]; memset(out, 0, sizeof(out));
    BITMAPINFO bi3 = bi2;
    int lines2 = GetDIBits(mem, dib, 0, 8, out, &bi3, DIB_RGB_COLORS);
    printf("dib lines=%d corner=%u,%u,%u other=%u,%u,%u\n", lines2, out[0], out[1], out[2], out[(5*8+5)*4], out[(5*8+5)*4+1], out[(5*8+5)*4+2]);

    // BitBlt between DCs with SRCINVERT and WHITENESS.
    HDC src = CreateCompatibleDC(screen);
    HBITMAP sb = CreateCompatibleBitmap(screen, 8, 8);
    SelectObject(src, sb);
    HBRUSH green = CreateSolidBrush(RGB(0, 255, 0));
    RECT r3 = {0, 0, 8, 8};
    FillRect(src, &r3, green);
    DeleteObject(green);
    SelectObject(mem, sb);
    BitBlt(mem, 0, 0, 8, 8, src, 0, 0, SRCCOPY);
    unsigned char o2[8*8*4]; memset(o2, 0, sizeof(o2));
    BITMAPINFO bi4; memset(&bi4, 0, sizeof(bi4)); bi4.bmiHeader.biSize = 40; bi4.bmiHeader.biWidth = 8; bi4.bmiHeader.biHeight = -8; bi4.bmiHeader.biPlanes = 1; bi4.bmiHeader.biBitCount = 32;
    GetDIBits(mem, sb, 0, 8, o2, &bi4, DIB_RGB_COLORS);
    printf("blt=%u,%u,%u\n", o2[0], o2[1], o2[2]);
    SelectObject(mem, old);

    // TrueType text metrics: real font advances, non-zero width, taller than 8px.
    SIZE sz = {0, 0};
    GetTextExtentPoint32W(screen, L"Hello", 5, &sz);
    printf("text w=%ld h=%ld\n", (long)sz.cx, (long)sz.cy);
    TextOutW(screen, 0, 0, L"Hello", 5);
    ReleaseDC(NULL, screen);
    return 0;
}
C
"$CC" -O1 "$OUT/gdi.c" -o "$OUT/gdi.exe" -lgdi32 -luser32

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/gdi.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- gdi"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^compat lines=16 px0=0,0,255$' || ok=0
echo "$out" | grep -q '^dib=1 bits=1$' || ok=0
echo "$out" | grep -q '^dib lines=8 corner=255,0,0 other=0,255,0$' || ok=0
echo "$out" | grep -q '^blt=0,255,0$' || ok=0
# TrueType path: w 30..49, h=16; fallback 8x8 path (no system fonts): 5*8=40, h=12.
echo "$out" | grep -qE '^text w=[3-9][0-9] h=(16|12)$' || ok=0
# P1 GDI completeness probe (AlphaBlend/TransparentBlt/GradientFill/Polyline/
# GetGlyphOutlineW/GetTextFaceW/EnumFontFamiliesExW/SaveDC-RestoreDC).
"$CC" -O1 "$HERE/p1.c" -o "$OUT/p1.exe" -lgdi32 -luser32 -lmsimg32
set +e
p1="$("$RT" "$OUT/p1.exe" 2>/dev/null)"; rc1=$?
set -e
echo "--- gdi p1"; echo "$p1"
[ "$rc1" -eq 0 ] || ok=0
echo "$p1" | grep -q '^alphablend ok=1 r=255 g=12[67] b=12[67]$' || ok=0
echo "$p1" | grep -qx 'transparentblt ok=1 key=ffffff green=00ff00' || ok=0
echo "$p1" | grep -qE '^gradientfill ok=1 left=fb0004 mid=800080 right=0800f7$' || ok=0
echo "$p1" | grep -qx 'polyline ok=1 px=000000 pen=1' || ok=0
echo "$p1" | grep -qx 'textface len=12 face=DejaVu Serif font=1' || ok=0
echo "$p1" | grep -q '^enumfonts ret=1 count=2$' || ok=0
echo "$p1" | grep -qE '^glyph metrics=1 box=[0-9]+x[0-9]+ adv=[0-9]+ bitmap=[0-9]+/[0-9]+ ones=[0-9]+$' || ok=0
echo "$p1" | grep -qx 'savedc sv=1 mid=090909 back=030201' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M11_GDI_PASS"; else echo "PHASE_M11_GDI_FAIL"; exit 1; fi
