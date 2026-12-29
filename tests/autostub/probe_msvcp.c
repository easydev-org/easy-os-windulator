/* Proves the msvcp140/concrt140 generic fallbacks are observable auto-stubs:
   an unimplemented C++ runtime export is resolved through GetProcAddress and
   called; WINDULATOR_AUTOSTUB_STRICT=1 exits 86 and WINDULATOR_VERBOSE logs
   AUTO-STUB msvcp140.dll!<name>. */
#include <windows.h>
#include <stdio.h>
int main(void) {
    HMODULE m = LoadLibraryA("msvcp140.dll");
    FARPROC p = m ? GetProcAddress(m, "_Lock_shared_ptr_spin_lock") : NULL;
    if (!p) { printf("missing\n"); return 2; }
    ((void (__stdcall *)(void))p)();
    printf("called\n");
    return 0;
}
