/* P1 GDI completeness probe: AlphaBlend, TransparentBlt, GradientFill,
   Polyline/PolyPolyline, CreatePenIndirect, GetGlyphOutlineW, GetTextFaceW,
   EnumFontFamiliesExW, CreateFontIndirectExW and real SaveDC/RestoreDC. */
#include <stdio.h>
#include <string.h>
#include <windows.h>

static DWORD blend_px(HDC dc, HBITMAP bm, int x, int y) {
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth = 64; bi.bmiHeader.biHeight = -32;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    unsigned char px[64*32*4]; memset(px, 0, sizeof px);
    HDC rd = CreateCompatibleDC(NULL);
    HGDIOBJ o = SelectObject(rd, bm);
    GetDIBits(rd, bm, 0, 32, px, &bi, DIB_RGB_COLORS);
    SelectObject(rd, o);
    DeleteDC(rd);
    int i = (y * 64 + x) * 4;
    return ((DWORD)px[i+2] << 16) | ((DWORD)px[i+1] << 8) | px[i];
}
static int font_cb(const LOGFONTW *lf, const TEXTMETRICW *tm, DWORD type, LPARAM lp) {
    (void)tm; (void)type;
    int *n = (int *)lp; (*n)++;
    if (*n == 1) wprintf(L"enum first=%ls\n", lf->lfFaceName);
    return 1;
}
int main(void) {
    HDC screen = GetDC(NULL);
    HDC mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 64, 32);
    HGDIOBJ old = SelectObject(mem, bm);

    /* white background */
    HBRUSH white = CreateSolidBrush(RGB(255, 255, 255));
    RECT rc = {0, 0, 64, 32}; FillRect(mem, &rc, white); DeleteObject(white);

    /* AlphaBlend: opaque red source, 50% constant alpha over white */
    HDC src = CreateCompatibleDC(screen);
    HBITMAP sbm = CreateCompatibleBitmap(screen, 16, 16);
    SelectObject(src, sbm);
    HBRUSH red = CreateSolidBrush(RGB(255, 0, 0));
    RECT r16 = {0, 0, 16, 16}; FillRect(src, &r16, red); DeleteObject(red);
    BLENDFUNCTION bf; bf.BlendOp = AC_SRC_OVER; bf.BlendFlags = 0; bf.SourceConstantAlpha = 128; bf.AlphaFormat = 0;
    BOOL ab = AlphaBlend(mem, 0, 0, 16, 16, src, 0, 0, 16, 16, bf);
    DWORD p = blend_px(mem, bm, 4, 4);
    printf("alphablend ok=%d r=%lu g=%lu b=%lu\n", ab, (p >> 16) & 255, (p >> 8) & 255, p & 255);

    /* TransparentBlt: source has a magenta key pixel and a green pixel */
    HBRUSH mag = CreateSolidBrush(RGB(255, 0, 255));
    RECT keyr = {0, 0, 8, 16}; FillRect(src, &keyr, mag); DeleteObject(mag);
    HBRUSH grn = CreateSolidBrush(RGB(0, 255, 0));
    RECT gr = {8, 0, 16, 16}; FillRect(src, &gr, grn); DeleteObject(grn);
    /* destination area at (20,0) is white; blit transparent with key magenta */
    BOOL tb = TransparentBlt(mem, 20, 0, 16, 16, src, 0, 0, 16, 16, RGB(255, 0, 255));
    DWORD k = blend_px(mem, bm, 22, 4);   /* key region -> stays white */
    DWORD g = blend_px(mem, bm, 30, 4);   /* green region copied */
    printf("transparentblt ok=%d key=%06lx green=%06lx\n", tb, k, g);

    /* GradientFill RECT_H: red -> blue over (0,20)-(64,32) */
    TRIVERTEX v[2];
    v[0].x = 0; v[0].y = 20; v[0].Red = 0xff00; v[0].Green = 0; v[0].Blue = 0; v[0].Alpha = 0;
    v[1].x = 64; v[1].y = 32; v[1].Red = 0; v[1].Green = 0; v[1].Blue = 0xff00; v[1].Alpha = 0;
    GRADIENT_RECT grc = {0, 1};
    BOOL gf = GradientFill(mem, v, 2, &grc, 1, GRADIENT_FILL_RECT_H);
    DWORD gl = blend_px(mem, bm, 1, 26), gmid = blend_px(mem, bm, 32, 26), gr2 = blend_px(mem, bm, 62, 26);
    printf("gradientfill ok=%d left=%06lx mid=%06lx right=%06lx\n", gf, gl, gmid, gr2);

    /* Polyline + CreatePenIndirect */
    LOGPEN lp; lp.lopnStyle = PS_SOLID; lp.lopnWidth.x = 1; lp.lopnWidth.y = 0; lp.lopnColor = RGB(0, 0, 0);
    HPEN pen = CreatePenIndirect(&lp);
    HGDIOBJ open = SelectObject(mem, pen);
    POINT pts[3] = {{2, 16}, {20, 16}, {20, 30}};
    BOOL pl = Polyline(mem, pts, 3);
    SelectObject(mem, open); DeleteObject(pen);
    /* line at y=16 from x=2..20 must be black; (10,16) is on the horizontal part */
    DWORD plp = blend_px(mem, bm, 10, 16);
    printf("polyline ok=%d px=%06lx pen=%d\n", pl, plp, pen != NULL);

    /* GetTextFaceW + CreateFontIndirectExW */
    LOGFONTW lf; memset(&lf, 0, sizeof lf);
    lf.lfHeight = -16; lf.lfWeight = FW_NORMAL; wcscpy(lf.lfFaceName, L"DejaVu Serif");
    HFONT f = CreateFontIndirectExW((const ENUMLOGFONTEXDVW *)&lf);
    HGDIOBJ of = SelectObject(mem, f);
    wchar_t face[64] = {0};
    int fl = GetTextFaceW(mem, 64, face);
    printf("textface len=%d face=%ls font=%d\n", fl, face, f != NULL);
    SelectObject(mem, of); DeleteObject(f);

    /* EnumFontFamiliesExW */
    LOGFONTW q; memset(&q, 0, sizeof q);
    int n = 0;
    int ef = EnumFontFamiliesExW(screen, &q, (FONTENUMPROCW)font_cb, (LPARAM)&n, 0);
    printf("enumfonts ret=%d count=%d\n", ef, n);

    /* GetGlyphOutlineW: GGO_METRICS and GGO_BITMAP */
    GLYPHMETRICS gm;
    MAT2 mat = {{0,1},{0,0},{0,0},{0,1}};
    DWORD r0 = GetGlyphOutlineW(screen, 'A', GGO_METRICS, &gm, 0, NULL, &mat);
    DWORD sz = GetGlyphOutlineW(screen, 'A', GGO_BITMAP, &gm, 0, NULL, &mat);
    unsigned char gbuf[2048]; memset(gbuf, 0, sizeof gbuf);
    DWORD r1 = GetGlyphOutlineW(screen, 'A', GGO_BITMAP, &gm, sizeof gbuf, gbuf, &mat);
    int ones = 0; for (DWORD i = 0; i < (r1 < sizeof gbuf ? r1 : sizeof gbuf); i++) for (int b = 0; b < 8; b++) ones += (gbuf[i] >> b) & 1;
    printf("glyph metrics=%lu box=%lux%lu adv=%d bitmap=%lu/%lu ones=%d\n", (unsigned long)r0, (unsigned long)gm.gmBlackBoxX, (unsigned long)gm.gmBlackBoxY, (int)gm.gmCellIncX, (unsigned long)sz, (unsigned long)r1, ones);

    /* SaveDC / RestoreDC restore the text colour */
    SetTextColor(mem, RGB(1, 2, 3));
    int sv = SaveDC(mem);
    SetTextColor(mem, RGB(9, 9, 9));
    COLORREF mid = GetTextColor(mem);
    RestoreDC(mem, sv);
    COLORREF back = GetTextColor(mem);
    printf("savedc sv=%d mid=%06lx back=%06lx\n", sv, (unsigned long)mid, (unsigned long)back);

    SelectObject(mem, old);
    DeleteDC(src); DeleteDC(mem); ReleaseDC(NULL, screen);
    return 0;
}
