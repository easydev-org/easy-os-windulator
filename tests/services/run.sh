#!/usr/bin/env bash
# M6 services/SCM test: Win32 guest opens the Service Control Manager, queries
# built-in services, creates a service, starts it (RUNNING), queries status and
# config, stops it, and deletes it; state persists across processes via
# $WINDULATOR_SERVICES.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"
cat > "$OUT/scmtest.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <winsvc.h>
int main(void) {
    int ok = 1;
    SC_HANDLE sc = OpenSCManagerA(NULL, NULL, SC_MANAGER_ALL_ACCESS);
    if (!sc) { printf("OpenSCManager failed %lu\n", GetLastError()); return 1; }
    // built-in service query
    SC_HANDLE ev = OpenServiceA(sc, "EventLog", SERVICE_QUERY_STATUS);
    if (!ev) { printf("OpenService EventLog failed\n"); ok = 0; }
    else {
        SERVICE_STATUS st;
        if (QueryServiceStatus(ev, &st)) printf("EventLog state=%lu\n", (unsigned long)st.dwCurrentState);
        else { ok = 0; printf("query EventLog failed\n"); }
        CloseServiceHandle(ev);
    }
    // create/start/stop/delete our test service
    const char *name = "WindulatorTestSvc";
    SC_HANDLE svc = CreateServiceA(sc, name, "Windulator Test Service",
        SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START,
        SERVICE_ERROR_NORMAL, "C:\\Windows\\System32\\windulator-test.exe", NULL, NULL, NULL, NULL, NULL);
    if (!svc) { printf("CreateService failed %lu\n", GetLastError()); ok = 0; }
    else {
        if (!StartServiceA(svc, 0, NULL)) { printf("StartService failed %lu\n", GetLastError()); ok = 0; }
        SERVICE_STATUS st;
        QueryServiceStatus(svc, &st);
        printf("test state=%lu\n", (unsigned long)st.dwCurrentState);
        ok &= st.dwCurrentState == SERVICE_RUNNING;
        DWORD need = 0;
        QueryServiceConfigA(svc, NULL, 0, &need);
        BYTE buf[512];
        if (QueryServiceConfigA(svc, (LPQUERY_SERVICE_CONFIGA)buf, sizeof buf, &need)) {
            printf("binpath=%s\n", ((LPQUERY_SERVICE_CONFIGA)buf)->lpBinaryPathName);
        } else { ok = 0; }
        CloseServiceHandle(svc);
    }
    // reopen by name (new handle) and stop/delete
    SC_HANDLE svc2 = OpenServiceA(sc, name, SERVICE_ALL_ACCESS);
    if (!svc2) { printf("reopen failed\n"); ok = 0; }
    else {
        SERVICE_STATUS st;
        ControlService(svc2, SERVICE_CONTROL_STOP, &st);
        printf("stopped state=%lu\n", (unsigned long)st.dwCurrentState);
        ok &= st.dwCurrentState == SERVICE_STOPPED;
        if (!DeleteService(svc2)) { printf("DeleteService failed\n"); ok = 0; }
        CloseServiceHandle(svc2);
    }
    printf("missing=%d\n", OpenServiceA(sc, "NoSuchService", SERVICE_QUERY_STATUS) == NULL);
    CloseServiceHandle(sc);
    printf("scm %s\n", ok ? "PASS" : "FAIL");
    return ok ? 0 : 1;
}
C
"$CC" -O1 "$OUT/scmtest.c" -o "$OUT/scmtest.exe" -ladvapi32
( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
rm -f $WTMP/windulator_scm_test.txt
set +e
out="$(WINDULATOR_SERVICES=$WTMP/windulator_scm_test.txt "$RT" "$OUT/scmtest.exe" 2>/dev/null)"; rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^EventLog state=4$' || ok=0
echo "$out" | grep -q '^test state=4$' || ok=0
echo "$out" | grep -q '^binpath=C:\\Windows\\System32\\windulator-test.exe$' || ok=0
echo "$out" | grep -q '^stopped state=1$' || ok=0
echo "$out" | grep -q '^missing=1$' || ok=0
echo "$out" | grep -q '^scm PASS$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M6_SERVICES_PASS"; else echo "PHASE_M6_SERVICES_FAIL"; exit 1; fi
