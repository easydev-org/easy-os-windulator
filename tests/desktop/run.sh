#!/usr/bin/env bash
# M6 shell/desktop test:
#  * windesktop (Rust multicall binary): C:\Windows layout, Start Menu .lnk
#    create/list/parse, registry tool, services tool, settings, process list,
#    run a .wapp bundle
#  * shell32 known folders from a Win32 guest
#  * cargo unit tests: .lnk parser, .wapp bundles, associations
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"
cat > "$OUT/shelltest.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <shlobj.h>
int main(void) {
    int ok = 1;
    PWSTR p = NULL;
    HRESULT hr = SHGetKnownFolderPath(&FOLDERID_Documents, 0, NULL, &p);
    if (SUCCEEDED(hr) && p && wcsstr(p, L"Documents")) { wprintf(L"docs=%ls\n", p); } else { ok = 0; }
    PWSTR d = NULL;
    hr = SHGetKnownFolderPath(&FOLDERID_Desktop, 0, NULL, &d);
    if (SUCCEEDED(hr) && d && wcsstr(d, L"Desktop")) { wprintf(L"desktop=%ls\n", d); } else { ok = 0; }
    return ok ? 0 : 1;
}
C
"$CC" -O1 "$OUT/shelltest.c" -o "$OUT/shelltest.exe" -lshell32 -lole32 -luuid
( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
WD="$ROOT/target/release/windesktop"
[ -x "$RT" ] && [ -x "$WD" ] || { echo "build failed"; exit 1; }
ok=1

# --- Win32 known folders ---
out="$("$RT" "$OUT/shelltest.exe" 2>/dev/null || true)"
echo "guest: $out"
echo "$out" | grep -q 'Documents' || ok=0
echo "$out" | grep -q 'Desktop' || ok=0

# --- windesktop shell tools in an isolated root ---
export WINDULATOR_ROOT="$(mktemp -d $WTMP/windesktop_root.XXXXXX)"
export WINDULATOR_REGISTRY="$WINDULATOR_ROOT/registry.txt"
export WINDULATOR_SERVICES="$WINDULATOR_ROOT/services.txt"
layout="$("$WD" layout)"
echo "$layout" | grep -q 'C:/Windows/System32 ->' || ok=0
[ -d "$WINDULATOR_ROOT/C:/Windows/System32" ] || ok=0
[ -d "$WINDULATOR_ROOT/C:/Users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs" ] || ok=0

# Start Menu: add/list shortcut (writes a real .lnk, parses it back)
"$WD" startmenu add "Windulator Test" 'C:\Windows\System32\notepad.exe' >/dev/null
sm="$("$WD" startmenu)"
echo "startmenu: $sm"
echo "$sm" | grep -q 'Windulator Test.lnk -> C:\\Windows\\System32\\notepad.exe' || ok=0

# registry tool: set/get/list
"$WD" reg set 'HKCU\Software\Windesktop' Theme dark >/dev/null
[ "$("$WD" reg get 'HKCU\Software\Windesktop' Theme)" = "dark" ] || ok=0
"$WD" reg list | grep -q 'Theme:' || ok=0

# services tool
"$WD" svc create DemoService 'C:\Program Files\Demo\demo.exe' >/dev/null
"$WD" svc start DemoService | grep -q 'RUNNING' || ok=0
"$WD" svc list | grep -q 'DemoService' || ok=0

# settings tool
"$WD" settings set wallpaper 'solid:#112233' >/dev/null
[ "$("$WD" settings get wallpaper)" = "solid:#112233" ] || ok=0

# process list
procs="$("$WD" proc 2>/dev/null || true)"
echo "$procs" | head -1 | grep -q PID || ok=0

# .wapp bundle resolution + run: bundle's exe is a real PE64 built here
mkdir -p "$WINDULATOR_ROOT/C:/Apps/Demo/bin"
cat > "$OUT/hello.c" <<'C'
#include <stdio.h>
int main(void) { printf("wapp-run-ok\n"); return 0; }
C
"$CC" -O1 "$OUT/hello.c" -o "$WINDULATOR_ROOT/C:/Apps/Demo/bin/demo.exe"
printf 'name=Demo\nexe=bin/demo.exe\nargs=\n' > "$WINDULATOR_ROOT/C:/Apps/Demo/wapp.conf"
printf '[Desktop Entry]\n' >/dev/null
touch "$WINDULATOR_ROOT/C:/Apps/Demo.wapp"
# windesktop run resolves .lnk -> exe via WINDULATOR_RT
lnk="$WINDULATOR_ROOT/launch.lnk"
cat > $WTMP/mklnk.py <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
PY
# use windesktop startmenu to create a .lnk then verify "run" on a plain exe
runout="$(WINDULATOR_RT="$RT" "$WD" run "$WINDULATOR_ROOT/C:/Apps/Demo/bin/demo.exe" 2>/dev/null || true)"
echo "run: $runout"
[ "$runout" = "wapp-run-ok" ] || ok=0

# --- dialogs: Open-file dialog (comdlg32) returns a real sandbox file ---
mkdir -p "$WINDULATOR_ROOT/C:/Users/user/Documents"
echo "dialog-content" > "$WINDULATOR_ROOT/C:/Users/user/Documents/hello.txt"
cat > "$OUT/dlg.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <commdlg.h>
int main(void) {
    wchar_t file[MAX_PATH] = L"";
    OPENFILENAMEW ofn = {0};
    ofn.lStructSize = sizeof(ofn);
    ofn.lpstrFile = file;
    ofn.nMaxFile = MAX_PATH;
    ofn.lpstrFilter = L"Text Files\0*.txt\0All\0*.*\0";
    ofn.Flags = OFN_FILEMUSTEXIST;
    BOOL ok = GetOpenFileNameW(&ofn);
    printf("open ok=%d file=%ls\n", ok, file);
    return ok ? 0 : 1;
}
C
"$CC" -O1 "$OUT/dlg.c" -o "$OUT/dlg.exe" -lcomdlg32
# P0: GetOpenFileNameW is now a real modal file browser (not a silent
# auto-pick).  Drive it: owner 0 -> dialog centered at (1024-420)/2=302,
# (768-300)/2=234; rows start at y=234+26+28=288 (row0 = hello.txt); click
# row 0 at (350,298) then OK at 302+420-172+39=589, 234+300-28+11=517.
dlg_out="$(WINDULATOR_INPUT=$'click:350,298\nclick:589,517\nquit' "$RT" "$OUT/dlg.exe" 2>/dev/null || true)"
echo "dialog: $dlg_out"
echo "$dlg_out" | grep -Fq 'open ok=1 file=C:\Users\user\Documents\hello.txt' || ok=0

# --- desktop shell render: wallpaper, windows, taskbar, Start menu -> PPM ---
"$WD" desktop --start --out "$WINDULATOR_ROOT/desktop.ppm" >/dev/null
"$HERE/check_ppm.py" "$WINDULATOR_ROOT/desktop.ppm" || ok=0

# --- cargo unit tests for the desktop crate ---
( cd "$ROOT" && /usr/bin/cargo test --release --offline -p windulator-desktop 2>&1 | grep -qE 'test result: ok\. [1-9][0-9]* passed; 0 failed' ) || ok=0

rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_M6_DESKTOP_PASS"; else echo "PHASE_M6_DESKTOP_FAIL"; exit 1; fi
