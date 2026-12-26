#!/usr/bin/env bash
# M9: UCRT breadth — integer/wide conversions (_strtoi64/_itoa_s/_itow_s),
# secure string functions (_strcpy_s/_strcat_s/_memcpy_s/_wcsncat_s),
# env (_dupenv_s/_putenv_s/_wgetenv), cwd/access/_stat64i32/_findfirst64,
# path split/make, ctype/math helpers, std::exception runtime helpers.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/ucrt.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <ctype.h>
#include <errno.h>
#include <direct.h>
#include <io.h>
#include <sys/stat.h>
#include <windows.h>

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    // conversions
    printf("strtoi64=%lld strtoui64=%llu\n",
           (long long)_strtoi64("  -1234567890123xyz", NULL, 10),
           (unsigned long long)_strtoui64("0xffffffffffff", NULL, 0));
    char b[32];
    _itoa_s(-42, b, sizeof(b), 10);
    printf("itoa=%s ", b);
    _ltoa_s(0x7fffffff, b, sizeof(b), 16);
    printf("ltoa16=%s ", b);
    _ui64toa_s(0xdeadbeefcafebabeULL, b, sizeof(b), 16);
    printf("ui64=%s\n", b);
    wchar_t wb[32];
    _itow_s(-777, wb, 32, 10);
    printf("itow=%ls ", wb);
    _ui64tow_s(0x1234abcdULL, wb, 32, 16);
    printf("ui64tow=%ls\n", wb);
    printf("wtoi=%d wtol=%lld wcstod=%.1f\n", _wtoi(L"  -55"), (long long)_wtol(L"987654321"), wcstod(L"3.5", NULL));

    // secure strings
    char s[32];
    int r1 = strcpy_s(s, sizeof(s), "hello");
    int r2 = strcat_s(s, sizeof(s), " world");
    int r3 = strcpy_s(s, 4, "too long");
    printf("strcpy_s=%d strcat_s=%d over=%d s=%s\n", r1, r2, r3, s);
    char m[8];
    int r4 = memcpy_s(m, sizeof(m), "abc", 4);
    int r5 = memcpy_s(m, 2, "abc", 4);
    printf("memcpy_s=%d over=%d m=%s\n", r4, r5, m);
    wchar_t ws[32];
    wcscpy_s(ws, 32, L"ab");
    wcsncat_s(ws, 32, L"cdef", 2);
    printf("wcs=%ls len=%u\n", ws, (unsigned)wcslen(ws));

    // ctype / string helpers
    printf("ctype=%d%d%d%d ", islower('a'), isprint(' '), ispunct('!'), isgraph('A'));
    char lo[] = "MiXeD"; _strlwr(lo);
    char up[] = "MiXeD"; _strupr(up);
    char rv[] = "abc"; _strrev(rv);
    printf("lo=%s up=%s rev=%s\n", lo, up, rv);
    printf("wcstol=%lld\n", (long long)wcstol(L"-0x1f", NULL, 0));

    // env
    _putenv_s("WINDULATOR_UCRT_VAR", "value42");
    char *ev = NULL; size_t el = 0;
    _dupenv_s(&ev, &el, "WINDULATOR_UCRT_VAR");
    printf("env=%s len=%u\n", ev ? ev : "-", (unsigned)el);
    free(ev);
    wchar_t *we = _wgetenv(L"WINDULATOR_UCRT_VAR");
    printf("wenv=%ls\n", we ? we : L"-");

    // cwd / access / stat / find
    char cwd[512]; _getcwd(cwd, sizeof(cwd));
    printf("cwd=%d ", cwd[0] != 0 ? 1 : 0);
    printf("access=%d %d ", _access(argv[1], 0), _access("C:\\no_such_windulator_file_zz", 0));
    struct _stat64i32 st;
    int sr = _stat64i32("windulator_stat_probe.txt", &st);
    printf("stat=%d size=%ld ", sr, (long)st.st_size);
    struct _finddata64i32_t fd; intptr_t fh = _findfirst64i32("C:\\no_such_dir_zz\\*", &fd);
    printf("find=%d\n", (int)fh);

    // path split/make
    char drv[8], dir[256], fn[256], ext[64];
    _splitpath_s("C:\\Users\\user\\docs\\file.txt", drv, 8, dir, 256, fn, 256, ext, 64);
    printf("split=%s|%s|%s|%s\n", drv, dir, fn, ext);
    char made[256];
    _makepath_s(made, 256, "D:", "\\a\\b\\", "name", ".dat");
    printf("make=%s\n", made);

    // math helpers
    double nan = 0.0 / 0.0;
    printf("isnan=%d finite=%d controlfp=%d\n", _isnan(nan), _finite(1.5), _controlfp_s(NULL, 0, 0));
    return 0;
}
C
"$CC" -O1 "$OUT/ucrt.c" -o "$OUT/ucrt.exe" -lucrt

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

printf 'stat-probe-data' > "$HERE/out/windulator_stat_probe.txt"
set +e
out="$(cd "$HERE/out" && "$RT" "$OUT/ucrt.exe" "$OUT/ucrt.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- ucrt"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^strtoi64=-1234567890123 strtoui64=281474976710655$' || ok=0
echo "$out" | grep -q '^itoa=-42 ltoa16=7fffffff ui64=deadbeefcafebabe$' || ok=0
echo "$out" | grep -q '^itow=-777 ui64tow=1234abcd$' || ok=0
echo "$out" | grep -q '^wtoi=-55 wtol=987654321 wcstod=3.5$' || ok=0
echo "$out" | grep -q '^strcpy_s=0 strcat_s=0 over=34 s=$' || ok=0
echo "$out" | grep -q '^memcpy_s=0 over=34 m=abc$' || ok=0
echo "$out" | grep -q '^wcs=abcd len=4$' || ok=0
echo "$out" | grep -q '^ctype=1111 lo=mixed up=MIXED rev=cba$' || ok=0
echo "$out" | grep -q '^wcstol=-31$' || ok=0
echo "$out" | grep -q '^env=value42 len=7$' || ok=0
echo "$out" | grep -q '^wenv=value42$' || ok=0
echo "$out" | grep -q '^cwd=1 access=0 -1 stat=0 size=[1-9][0-9]* find=-1$' || ok=0
echo "$out" | grep -q '^split=C:|\\Users\\user\\docs\\|file|.txt$' || ok=0
echo "$out" | grep -q '^make=D:\\a\\b\\name.dat$' || ok=0
echo "$out" | grep -q '^isnan=1 finite=1 controlfp=0$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M9_UCRT_PASS"; else echo "PHASE_M9_UCRT_FAIL"; exit 1; fi
