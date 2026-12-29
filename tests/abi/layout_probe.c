#include <stdio.h>
#include <stddef.h>
#include <windows.h>
#include <commctrl.h>
#include <winternl.h>
int main(void) {
    printf("CONTEXT %zu %zu %zu %zu\n", sizeof(CONTEXT), offsetof(CONTEXT, Rip), offsetof(CONTEXT, Rsp), offsetof(CONTEXT, ContextFlags));
    printf("MBI %zu %zu %zu %zu %zu\n", sizeof(MEMORY_BASIC_INFORMATION), offsetof(MEMORY_BASIC_INFORMATION, BaseAddress), offsetof(MEMORY_BASIC_INFORMATION, RegionSize), offsetof(MEMORY_BASIC_INFORMATION, State), offsetof(MEMORY_BASIC_INFORMATION, Protect));
    printf("EXCREC %zu %zu %zu %zu\n", sizeof(EXCEPTION_RECORD), offsetof(EXCEPTION_RECORD, ExceptionCode), offsetof(EXCEPTION_RECORD, ExceptionAddress), offsetof(EXCEPTION_RECORD, ExceptionInformation));
    printf("RF %zu %zu %zu %zu\n", sizeof(RUNTIME_FUNCTION), offsetof(RUNTIME_FUNCTION, BeginAddress), offsetof(RUNTIME_FUNCTION, EndAddress), offsetof(RUNTIME_FUNCTION, UnwindData));
    printf("SYSTEM_INFO %zu\n", sizeof(SYSTEM_INFO));
    printf("OVERLAPPED %zu %zu %zu\n", sizeof(OVERLAPPED), offsetof(OVERLAPPED, Internal), offsetof(OVERLAPPED, hEvent));
    printf("CRITICAL_SECTION %zu\n", sizeof(CRITICAL_SECTION));
    printf("SECURITY_ATTRIBUTES %zu %zu %zu\n", sizeof(SECURITY_ATTRIBUTES), offsetof(SECURITY_ATTRIBUTES, lpSecurityDescriptor), offsetof(SECURITY_ATTRIBUTES, bInheritHandle));
    printf("PROCESSOR_NUMBER %zu %zu %zu\n", sizeof(PROCESSOR_NUMBER), offsetof(PROCESSOR_NUMBER, Group), offsetof(PROCESSOR_NUMBER, Number));
    printf("GROUP_AFFINITY %zu %zu %zu\n", sizeof(GROUP_AFFINITY), offsetof(GROUP_AFFINITY, Mask), offsetof(GROUP_AFFINITY, Group));
    printf("SLPI %zu %zu %zu\n", sizeof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION, ProcessorMask), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION, Relationship));
    printf("SLPIEX %zu %zu %zu\n", sizeof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Relationship), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size));
    printf("GROUP_REL %zu %zu %zu\n", sizeof(GROUP_RELATIONSHIP), offsetof(GROUP_RELATIONSHIP, MaximumGroupCount), offsetof(GROUP_RELATIONSHIP, GroupInfo));
    printf("SYSTEM_INFO_FIELDS %zu %zu %zu %zu %zu\n", offsetof(SYSTEM_INFO, wProcessorArchitecture), offsetof(SYSTEM_INFO, dwPageSize), offsetof(SYSTEM_INFO, dwActiveProcessorMask), offsetof(SYSTEM_INFO, dwNumberOfProcessors), offsetof(SYSTEM_INFO, dwAllocationGranularity));
    printf("STARTUPINFO %zu %zu\n", sizeof(STARTUPINFOW), offsetof(STARTUPINFOW, hStdInput));
    printf("PROCESS_INFORMATION %zu %zu %zu\n", sizeof(PROCESS_INFORMATION), offsetof(PROCESS_INFORMATION, hProcess), offsetof(PROCESS_INFORMATION, dwProcessId));
    printf("UNICODE_STRING %zu %zu %zu\n", sizeof(UNICODE_STRING), offsetof(UNICODE_STRING, Buffer), offsetof(UNICODE_STRING, Length));
    printf("SYSTEMTIME %zu %zu %zu\n", sizeof(SYSTEMTIME), offsetof(SYSTEMTIME, wYear), offsetof(SYSTEMTIME, wMilliseconds));
    printf("SYNC_SIZES %zu %zu %zu\n", sizeof(SRWLOCK), sizeof(CONDITION_VARIABLE), sizeof(INIT_ONCE));
    printf("PAINTSTRUCT %zu %zu %zu %zu %zu %zu\n", sizeof(PAINTSTRUCT), offsetof(PAINTSTRUCT, hdc), offsetof(PAINTSTRUCT, fErase), offsetof(PAINTSTRUCT, rcPaint), offsetof(PAINTSTRUCT, fRestore), offsetof(PAINTSTRUCT, fIncUpdate));
    printf("LOGFONTW %zu %zu %zu %zu\n", sizeof(LOGFONTW), offsetof(LOGFONTW, lfHeight), offsetof(LOGFONTW, lfWeight), offsetof(LOGFONTW, lfFaceName));
    printf("TEXTMETRICW %zu %zu %zu %zu %zu %zu %zu\n", sizeof(TEXTMETRICW), offsetof(TEXTMETRICW, tmHeight), offsetof(TEXTMETRICW, tmAveCharWidth), offsetof(TEXTMETRICW, tmWeight), offsetof(TEXTMETRICW, tmItalic), offsetof(TEXTMETRICW, tmCharSet), offsetof(TEXTMETRICW, tmOverhang));
    printf("BITMAP %zu %zu %zu %zu %zu\n", sizeof(BITMAP), offsetof(BITMAP, bmWidth), offsetof(BITMAP, bmHeight), offsetof(BITMAP, bmBitsPixel), offsetof(BITMAP, bmBits));
    printf("ICONINFO %zu %zu %zu %zu %zu\n", sizeof(ICONINFO), offsetof(ICONINFO, fIcon), offsetof(ICONINFO, xHotspot), offsetof(ICONINFO, hbmMask), offsetof(ICONINFO, hbmColor));
    printf("WNDCLASSEXW %zu %zu %zu %zu %zu %zu %zu %zu\n", sizeof(WNDCLASSEXW), offsetof(WNDCLASSEXW, lpfnWndProc), offsetof(WNDCLASSEXW, hInstance), offsetof(WNDCLASSEXW, hbrBackground), offsetof(WNDCLASSEXW, lpszMenuName), offsetof(WNDCLASSEXW, lpszClassName), offsetof(WNDCLASSEXW, hIconSm), offsetof(WNDCLASSEXW, cbSize));
    printf("MSG %zu %zu %zu %zu %zu %zu\n", sizeof(MSG), offsetof(MSG, hwnd), offsetof(MSG, message), offsetof(MSG, wParam), offsetof(MSG, lParam), offsetof(MSG, pt));
    printf("CREATESTRUCTW %zu %zu %zu %zu %zu %zu %zu %zu\n", sizeof(CREATESTRUCTW), offsetof(CREATESTRUCTW, lpCreateParams), offsetof(CREATESTRUCTW, hInstance), offsetof(CREATESTRUCTW, hMenu), offsetof(CREATESTRUCTW, hwndParent), offsetof(CREATESTRUCTW, cy), offsetof(CREATESTRUCTW, style), offsetof(CREATESTRUCTW, lpszClass));
    printf("LVITEMW %zu %zu %zu %zu %zu %zu %zu %zu %zu %zu\n", sizeof(LVITEMW), offsetof(LVITEMW, mask), offsetof(LVITEMW, iItem), offsetof(LVITEMW, iSubItem), offsetof(LVITEMW, state), offsetof(LVITEMW, stateMask), offsetof(LVITEMW, pszText), offsetof(LVITEMW, cchTextMax), offsetof(LVITEMW, iImage), offsetof(LVITEMW, lParam));
    printf("TBBUTTON %zu %zu %zu %zu %zu\n", sizeof(TBBUTTON), offsetof(TBBUTTON, iBitmap), offsetof(TBBUTTON, idCommand), offsetof(TBBUTTON, fsState), offsetof(TBBUTTON, iString));
    printf("REBARBANDINFOW %zu %zu %zu %zu %zu %zu %zu\n", sizeof(REBARBANDINFOW), offsetof(REBARBANDINFOW, cbSize), offsetof(REBARBANDINFOW, fMask), offsetof(REBARBANDINFOW, fStyle), offsetof(REBARBANDINFOW, hwndChild), offsetof(REBARBANDINFOW, cxMinChild), offsetof(REBARBANDINFOW, cyMinChild));
    printf("DLGTEMPLATE %zu %zu %zu %zu %zu\n", sizeof(DLGTEMPLATE), offsetof(DLGTEMPLATE, style), offsetof(DLGTEMPLATE, cdit), offsetof(DLGTEMPLATE, x), offsetof(DLGTEMPLATE, cx));
    printf("DLGITEMTEMPLATE %zu %zu %zu %zu %zu\n", sizeof(DLGITEMTEMPLATE), offsetof(DLGITEMTEMPLATE, style), offsetof(DLGITEMTEMPLATE, x), offsetof(DLGITEMTEMPLATE, cx), offsetof(DLGITEMTEMPLATE, id));
    printf("DRAWITEMSTRUCT %zu %zu %zu %zu %zu %zu %zu %zu %zu\n", sizeof(DRAWITEMSTRUCT), offsetof(DRAWITEMSTRUCT, CtlType), offsetof(DRAWITEMSTRUCT, itemID), offsetof(DRAWITEMSTRUCT, itemAction), offsetof(DRAWITEMSTRUCT, hDC), offsetof(DRAWITEMSTRUCT, rcItem), offsetof(DRAWITEMSTRUCT, itemData), offsetof(DRAWITEMSTRUCT, hwndItem), offsetof(DRAWITEMSTRUCT, itemState));
    printf("NMLISTVIEW %zu %zu %zu %zu %zu %zu %zu %zu %zu\n", sizeof(NMLISTVIEW), offsetof(NMLISTVIEW, hdr), offsetof(NMLISTVIEW, iItem), offsetof(NMLISTVIEW, iSubItem), offsetof(NMLISTVIEW, uNewState), offsetof(NMLISTVIEW, uOldState), offsetof(NMLISTVIEW, uChanged), offsetof(NMLISTVIEW, ptAction), offsetof(NMLISTVIEW, lParam));
    return 0;
}
