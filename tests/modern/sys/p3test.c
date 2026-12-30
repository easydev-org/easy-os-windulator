/* Test DLL loaded via AddDllDirectory + LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS). */
#include <windows.h>
__declspec(dllexport) int WINAPI p3_add(int a, int b) { return a + b; }
