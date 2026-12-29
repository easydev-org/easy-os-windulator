#!/usr/bin/env bash
# M12: shell layer — shlwapi path functions (PathCombineW/PathFileExistsW/
# PathRemoveFileSpecW/PathFindFileNameW/PathFindExtensionW/PathRenameExtensionW/
# PathAddBackslashW/PathCanonicalizeW/PathStripPathW/CharLowerW/StrStrIW/
# StrCmpIW), shell32 (SHGetKnownFolderPath, SHGetFolderPathW,
# SHCreateDirectoryExW, SHFileOperationW copy/move/delete, CommandLineToArgvW,
# ShellExecuteW launching a real PE child), and version.dll reading
# VS_VERSION_INFO from a PE's RT_VERSION resource.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
RC="${RC:-x86_64-w64-mingw32-windres}"
OUT="$HERE/out"
mkdir -p "$OUT"

# --- versioned child PE (real VS_VERSION_INFO resource) ---------------------
cat > "$OUT/child.c" <<'C'
#include <stdio.h>
int main(int argc, char **argv) { printf("shell-child argc=%d arg1=%s\n", argc, argc > 1 ? argv[1] : "-"); return 0; }
C
cat > "$OUT/ver.rc" <<'RC'
#include <winver.h>
1 VERSIONINFO
FILEVERSION 4,2,1,7
PRODUCTVERSION 4,2,0,0
FILEFLAGSMASK 0x3f
FILEFLAGS 0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
FILESUBTYPE 0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Windulator Project\0"
      VALUE "FileDescription", "Windulator Shell Test\0"
      VALUE "FileVersion", "4.2.1.7\0"
      VALUE "ProductName", "Windulator\0"
      VALUE "ProductVersion", "4.2.0.0\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
RC
"$RC" -I "$OUT" "$OUT/ver.rc" -O coff -o "$OUT/ver.o"
"$CC" -O1 "$OUT/child.c" "$OUT/ver.o" -o "$OUT/child.exe"

# --- shell test guest -------------------------------------------------------
cat > "$OUT/shell.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <shlwapi.h>
#include <shlobj.h>
#include <shellapi.h>

int main(int argc, char **argv) {
    if (argc < 4) return 2;
    const char *child = argv[1];
    const char *workdir = argv[2];
    const char *versioned = argv[3];

    // shlwapi path functions
    wchar_t buf[260];
    PathCombineW(buf, L"C:\\Users\\user\\docs", L"file.txt");
    printf("combine=%ls\n", buf);
    PathCombineW(buf, L"C:\\Users\\user\\docs", L"D:\\abs\\x.txt");
    printf("combine_abs=%ls\n", buf);
    PathRemoveFileSpecW(buf);
    printf("rmfile=%ls\n", buf);
    wchar_t p2[260] = L"C:\\a\\b\\name.tar.gz";
    PathRemoveFileSpecW(p2);
    wprintf(L"rmfile2=%ls ", p2);
    wchar_t *fn = PathFindFileNameW(L"C:\\a\\b\\name.tar.gz");
    wchar_t *ex = PathFindExtensionW(L"C:\\a\\b\\name.tar.gz");
    printf("fn=%ls ext=%ls\n", fn, ex);
    wchar_t p3[260] = L"C:\\a\\b\\old.txt";
    PathRenameExtensionW(p3, L".log");
    printf("renewext=%ls\n", p3);
    wchar_t p4[260] = L"C:\\a\\b";
    PathAddBackslashW(p4);
    printf("addbs=%ls ", p4);
    wchar_t p5[260] = L"C:\\a\\b\\..\\c\\.\\d\\..";
    PathCanonicalizeW(buf, p5);
    printf("canon=%ls ", buf);
    wchar_t p6[260] = L"C:\\dir\\file.txt";
    PathStripPathW(p6);
    printf("strip=%ls ", p6);
    wchar_t p7[260] = L"MiXeD";
    CharLowerW(p7);
    printf("lower=%ls ", p7);
    wchar_t hay[64] = L"Hello Windulator World";
    wchar_t *hit = StrStrIW(hay, L"windulator");
    printf("strstri=%ls ", hit ? hit : L"-");
    printf("cmp=%d rel=%d,%d\n", StrCmpIW(L"abc", L"ABC"), PathIsRelativeW(L"a\\b"), PathIsRelativeW(L"C:\\a"));

    // SHGetKnownFolderPath + SHGetFolderPathW
    PWSTR docs = NULL;
    HRESULT hr = SHGetKnownFolderPath(&FOLDERID_Documents, 0, NULL, &docs);
    printf("docs=%d %ls\n", SUCCEEDED(hr) && docs && wcsstr(docs, L"Documents") != NULL, docs ? docs : L"");
    wchar_t prof[260] = L"";
    hr = SHGetFolderPathW(NULL, CSIDL_PROFILE, NULL, 0, prof);
    printf("profile=%d len=%d\n", hr == S_OK && wcslen(prof) > 0, (int)wcslen(prof));

    // SHCreateDirectoryExW
    wchar_t dir[260];
    swprintf(dir, 260, L"%hs\\newdir\\sub", workdir);
    int cd = SHCreateDirectoryExW(NULL, dir, NULL);
    DWORD attr = GetFileAttributesW(dir);
    printf("mkdir=%d dir=%d\n", cd, (attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY)));

    // SHFileOperationW: copy, move, delete
    wchar_t src[260], dst[260], from[520], to[520];
    swprintf(src, 260, L"%hs\\src.txt", workdir);
    swprintf(dst, 260, L"%hs\\dst.txt", workdir);
    HANDLE f = CreateFileW(src, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD w = 0; WriteFile(f, "shfileop", 8, &w, NULL); CloseHandle(f);
    swprintf(from, 520, L"%ls%c%c", src, 0, 0);
    swprintf(to, 520, L"%ls%c%c", dst, 0, 0);
    SHFILEOPSTRUCTW op; memset(&op, 0, sizeof(op));
    op.wFunc = FO_COPY; op.pFrom = from; op.pTo = to;
    int r1 = SHFileOperationW(&op);
    wchar_t moved[260]; swprintf(moved, 260, L"%hs\\moved.txt", workdir);
    swprintf(from, 520, L"%ls%c%c", dst, 0, 0);
    swprintf(to, 520, L"%ls%c%c", moved, 0, 0);
    memset(&op, 0, sizeof(op)); op.wFunc = FO_MOVE; op.pFrom = from; op.pTo = to;
    int r2 = SHFileOperationW(&op);
    char chk[16] = {0};
    f = CreateFileW(moved, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    DWORD got = 0; ReadFile(f, chk, 8, &got, NULL); CloseHandle(f);
    swprintf(from, 520, L"%ls%c%c", moved, 0, 0);
    memset(&op, 0, sizeof(op)); op.wFunc = FO_DELETE; op.pFrom = from;
    int r3 = SHFileOperationW(&op);
    printf("fileop copy=%d move=%d delete=%d content=%s gone=%d\n", r1, r2, r3, chk, !PathFileExistsW(moved));

    // CommandLineToArgvW
    int nargs = 0;
    LPWSTR *av = CommandLineToArgvW(L"prog.exe \"two words\" third", &nargs);
    printf("argv n=%d a1=%ls a2=%ls\n", nargs, av[1], av[2]);

    // version.dll: read VS_VERSION_INFO from the versioned PE resource
    wchar_t vpath[260];
    MultiByteToWideChar(CP_UTF8, 0, versioned, -1, vpath, 260);
    DWORD vh = 0;
    DWORD vsz = GetFileVersionInfoSizeW(vpath, &vh);
    printf("vsize=%d\n", (int)(vsz > 0));
    char *vdata = (char *)malloc(vsz ? vsz : 1);
    BOOL vg = GetFileVersionInfoW(vpath, 0, vsz, vdata);
    printf("vinfo=%d\n", vg);
    VS_FIXEDFILEINFO *ffi = NULL; UINT flen = 0;
    BOOL q1 = VerQueryValueW(vdata, L"\\", (LPVOID *)&ffi, &flen);
    printf("fixed=%d ver=%u.%u.%u.%u\n", q1 && ffi,
           (unsigned)HIWORD(ffi->dwFileVersionMS), (unsigned)LOWORD(ffi->dwFileVersionMS),
           (unsigned)HIWORD(ffi->dwFileVersionLS), (unsigned)LOWORD(ffi->dwFileVersionLS));
    wchar_t *company = NULL; UINT clen = 0;
    BOOL q2 = VerQueryValueW(vdata, L"\\StringFileInfo\\040904b0\\CompanyName", (LPVOID *)&company, &clen);
    wchar_t *desc = NULL; UINT dlen = 0;
    BOOL q3 = VerQueryValueW(vdata, L"\\StringFileInfo\\040904b0\\FileDescription", (LPVOID *)&desc, &dlen);
    wprintf(L"company=%ls desc=%ls\n", q2 ? company : L"-", q3 ? desc : L"-");
    free(vdata);

    // ShellExecuteW launching a real PE child (synchronous wait via temp file).
    wchar_t wchild[260];
    MultiByteToWideChar(CP_UTF8, 0, child, -1, wchild, 260);
    HINSTANCE se = ShellExecuteW(NULL, L"open", wchild, L"from-shell", NULL, SW_SHOWNORMAL);
    printf("shellexec=%d\n", (int)(intptr_t)se > 32);
    Sleep(1500);
    return 0;
}
C
"$CC" -O1 "$OUT/shell.c" -o "$OUT/shell.exe" -lshell32 -lshlwapi -lversion -lole32 -luuid

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

export WINDULATOR_ROOT="$(mktemp -d $WTMP/windulator_shell_root.XXXXXX)"
work="$(mktemp -d $WTMP/windulator_shell_work.XXXXXX)"
set +e
out="$(WINDULATOR_RT="$RT" "$RT" "$OUT/shell.exe" "$OUT/child.exe" "$work" "$OUT/child.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- shell"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^combine=C:\\Users\\user\\docs\\file.txt$' || ok=0
echo "$out" | grep -q '^combine_abs=D:\\abs\\x.txt$' || ok=0
echo "$out" | grep -q '^rmfile=D:\\abs$' || ok=0
echo "$out" | grep -q '^rmfile2=C:\\a\\b fn=name.tar.gz ext=.gz$' || ok=0
echo "$out" | grep -q '^renewext=C:\\a\\b\\old.log$' || ok=0
echo "$out" | grep -q '^addbs=C:\\a\\b\\ canon=C:\\a\\c strip=file.txt lower=mixed strstri=Windulator World cmp=0 rel=1,0$' || ok=0
echo "$out" | grep -q '^docs=1 .*Documents$' || ok=0
echo "$out" | grep -q '^profile=1 len=[0-9][0-9]*$' || ok=0
echo "$out" | grep -q '^mkdir=0 dir=1$' || ok=0
echo "$out" | grep -q '^fileop copy=0 move=0 delete=0 content=shfileop gone=1$' || ok=0
echo "$out" | grep -q '^argv n=3 a1=two words a2=third$' || ok=0
echo "$out" | grep -q '^vsize=1$' || ok=0
echo "$out" | grep -q '^vinfo=1$' || ok=0
echo "$out" | grep -q '^fixed=1 ver=4.2.1.7$' || ok=0
echo "$out" | grep -q '^company=Windulator Project desc=Windulator Shell Test$' || ok=0
echo "$out" | grep -q '^shellexec=1$' || ok=0
rm -rf "$work" "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_M12_SHELL_PASS"; else echo "PHASE_M12_SHELL_FAIL"; exit 1; fi
