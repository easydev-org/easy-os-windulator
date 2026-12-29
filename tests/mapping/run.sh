#!/usr/bin/env bash
# M8: real file mappings — CreateFileMappingW on a file, MapViewOfFile read +
# write-through, second view sees the change, named mapping shared between
# views, anonymous mapping (hFile=NULL) pagefile-backed, OpenFileMappingW,
# UnmapViewOfFile.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/map.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    const char *path = argv[1];
    // Create a 16-byte file.
    HANDLE f = CreateFileA(path, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) { printf("create fail %lu\n", GetLastError()); return 1; }
    DWORD w = 0;
    WriteFile(f, "0123456789abcdef", 16, &w, NULL);

    // Map the file read/write.
    HANDLE m = CreateFileMappingW(f, NULL, PAGE_READWRITE, 0, 0, NULL);
    printf("map=%d\n", m != NULL);
    char *v1 = (char *)MapViewOfFile(m, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    printf("view=%d content=%.16s\n", v1 != NULL, v1 ? v1 : "");
    v1[0] = 'X';
    v1[15] = 'Z';
    char *v2 = (char *)MapViewOfFile(m, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    printf("view2=%d sees=%.16s\n", v2 != NULL, v2 ? v2 : "");
    UnmapViewOfFile(v2);
    UnmapViewOfFile(v1);
    CloseHandle(m);
    CloseHandle(f);

    // Reopen and verify the write-through landed in the file.
    f = CreateFileA(path, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    char buf[32] = {0};
    ReadFile(f, buf, 16, &w, NULL);
    printf("file=%.16s\n", buf);
    CloseHandle(f);

    // Named mapping shared across OpenFileMappingW.
    HANDLE anon = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 4096, L"Local\\windulator_test_map");
    printf("anon=%d\n", anon != NULL);
    char *a1 = (char *)MapViewOfFile(anon, FILE_MAP_ALL_ACCESS, 0, 0, 4096);
    strcpy(a1, "shared-page");
    HANDLE anon2 = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, L"Local\\windulator_test_map");
    char *a2 = (char *)MapViewOfFile(anon2, FILE_MAP_ALL_ACCESS, 0, 0, 4096);
    printf("anon2=%d sees=%s\n", anon2 != NULL, a2 ? a2 : "");
    a2[0] = 'S';
    printf("anon1 sees=%s\n", a1);
    UnmapViewOfFile(a2);
    UnmapViewOfFile(a1);
    CloseHandle(anon2);
    CloseHandle(anon);

    // OVERLAPPED: positioned write/read without moving the file pointer,
    // completion event signalled, GetOverlappedResult reports byte count.
    f = CreateFileA(path, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    HANDLE ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    OVERLAPPED ov; memset(&ov, 0, sizeof(ov));
    ov.Offset = 4; ov.hEvent = ev;
    DWORD wr = 0;
    BOOL okw = WriteFile(f, "WXYZ", 4, &wr, &ov);
    DWORD got = 0;
    BOOL okr = GetOverlappedResult(f, &ov, &got, TRUE);
    printf("ovw=%d bytes=%lu ev=%lu\n", okw, (unsigned long)got, (unsigned long)WaitForSingleObject(ev, 1000));
    memset(&ov, 0, sizeof(ov)); ov.Offset = 0; ov.hEvent = ev;
    char rbuf[32] = {0}; DWORD rd = 0;
    BOOL okr2 = ReadFile(f, rbuf, 16, &rd, &ov);
    BOOL okr3 = GetOverlappedResult(f, &ov, &rd, TRUE);
    printf("ovr=%d res=%d content=%.16s\n", okr2, okr3, rbuf);
    CloseHandle(ev);
    CloseHandle(f);
    return 0;
}
C
"$CC" -O1 "$OUT/map.c" -o "$OUT/map.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

work="$(mktemp -d $WTMP/windulator_map.XXXXXX)"
set +e
out="$("$RT" "$OUT/map.exe" "$work/data.bin" 2>/dev/null)"; rc=$?
set -e
echo "--- mapping"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^map=1$' || ok=0
echo "$out" | grep -q '^view=1 content=0123456789abcdef$' || ok=0
echo "$out" | grep -q '^view2=1 sees=X123456789abcdeZ$' || ok=0
echo "$out" | grep -q '^file=X123456789abcdeZ$' || ok=0
echo "$out" | grep -q '^anon=1$' || ok=0
echo "$out" | grep -q '^anon2=1 sees=shared-page$' || ok=0
echo "$out" | grep -q '^anon1 sees=Shared-page$' || ok=0
echo "$out" | grep -q '^ovw=1 bytes=4 ev=0$' || ok=0
echo "$out" | grep -q '^ovr=1 res=1 content=X123WXYZ89abcdeZ$' || ok=0
rm -rf "$work"
if [ "$ok" -eq 1 ]; then echo "PHASE_M8_MAPPING_PASS"; else echo "PHASE_M8_MAPPING_FAIL"; exit 1; fi
