/* P1: calls a metadata-surface API that has no real implementation yet.  The
   auto-stub must log `AUTO-STUB dll!name`; with WINDULATOR_AUTOSTUB_STRICT=1
   the process must fail with exit code 86 instead of silently returning 0. */
#include <windows.h>
int main(void) {
    MessageBeep(0);
    return 0;
}
