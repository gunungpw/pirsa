// Win32 helpers for the Pirsa Blood port.
//
// Kept in C so Blood only needs plain `extern service` declarations:
//   - wide (UTF-16) ShellExecuteW launching and opening,
//   - shell:AppsFolder COM enumeration (packaged/UWP apps) written as a
//     UTF-8 `name<TAB>parsing_name` text file,
//   - clipboard sequence, text read (to a UTF-8 file) and text write.

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <wingdi.h>
#include <dwmapi.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <shlobj.h>
#include <objbase.h>

static const GUID PIRSA_FOLDERID_AppsFolder = {
    0x1e87508d, 0x89c2, 0x42f0, {0x8a, 0x7e, 0x64, 0x5a, 0x0f, 0x50, 0xca, 0x58}};
static const GUID PIRSA_BHID_EnumItems = {
    0x94f60519, 0x2850, 0x4924, {0xaa, 0x5a, 0xd1, 0x5e, 0x84, 0x86, 0x80, 0x39}};
static const IID PIRSA_IID_IShellItem = {
    0x43826d1e, 0xe718, 0x42ee, {0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe}};
static const IID PIRSA_IID_IEnumShellItems = {
    0x70629033, 0xe363, 0x4a28, {0xa5, 0x67, 0x0d, 0xb7, 0x80, 0x06, 0xe6, 0xd7}};
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#ifndef DWMWA_WINDOW_CORNER_PREFERENCE
#define DWMWA_WINDOW_CORNER_PREFERENCE 33
#endif
#ifndef DWMWCP_DONOTROUND
#define DWMWCP_DONOTROUND 1
#endif
#ifndef DWMWA_SYSTEMBACKDROP_TYPE
#define DWMWA_SYSTEMBACKDROP_TYPE 38
#endif
#ifndef DWMSBT_NONE
#define DWMSBT_NONE 1
#endif

static char *pirsa_wide_to_utf8(const wchar_t *wide) {
    if (!wide) {
        return NULL;
    }
    int size = WideCharToMultiByte(CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL);
    if (size <= 0) {
        return NULL;
    }
    char *out = (char *)malloc((size_t)size);
    if (!out) {
        return NULL;
    }
    WideCharToMultiByte(CP_UTF8, 0, wide, -1, out, size, NULL, NULL);
    return out;
}

static wchar_t *pirsa_utf8_to_wide(const char *text) {
    if (!text) {
        return NULL;
    }
    int size = MultiByteToWideChar(CP_UTF8, 0, text, -1, NULL, 0);
    if (size <= 0) {
        return NULL;
    }
    wchar_t *out = (wchar_t *)malloc(sizeof(wchar_t) * (size_t)size);
    if (!out) {
        return NULL;
    }
    MultiByteToWideChar(CP_UTF8, 0, text, -1, out, size);
    return out;
}

static int pirsa_handle_ok(HANDLE h) {
    return h != NULL && h != INVALID_HANDLE_VALUE;
}

// Attaches a GUI-subsystem executable to the invoking console (or allocates
// one when launched standalone), wiring both CRT streams and Win32 standard
// handles so embedded CLI commands can read stdin and write stdout/stderr.
void pirsa_attach_console(void) {
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    HANDLE err = GetStdHandle(STD_ERROR_HANDLE);
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
    if (pirsa_handle_ok(out) && pirsa_handle_ok(err) && pirsa_handle_ok(in)) {
        return;
    }
    if (!AttachConsole(ATTACH_PARENT_PROCESS)) {
        if (!AllocConsole()) {
            return;
        }
    }
    FILE *stream = NULL;
    if (!pirsa_handle_ok(out)) {
        freopen_s(&stream, "CONOUT$", "w", stdout);
        HANDLE h = CreateFileW(
            L"CONOUT$", GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE, NULL,
            OPEN_EXISTING, 0, NULL);
        if (pirsa_handle_ok(h)) {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
        }
    }
    if (!pirsa_handle_ok(err)) {
        freopen_s(&stream, "CONOUT$", "w", stderr);
        HANDLE h = CreateFileW(
            L"CONOUT$", GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE, NULL,
            OPEN_EXISTING, 0, NULL);
        if (pirsa_handle_ok(h)) {
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
    if (!pirsa_handle_ok(in)) {
        freopen_s(&stream, "CONIN$", "r", stdin);
        HANDLE h = CreateFileW(
            L"CONIN$", GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE, NULL,
            OPEN_EXISTING, 0, NULL);
        if (pirsa_handle_ok(h)) {
            SetStdHandle(STD_INPUT_HANDLE, h);
        }
    }
}

static int pirsa_write_all(const char *path, const char *data, size_t len) {
    FILE *file = NULL;
    if (!path) {
        return 0;
    }
    if (fopen_s(&file, path, "wb") != 0 || !file) {
        return 0;
    }
    size_t wrote = len == 0 ? 0 : fwrite(data, 1, len, file);
    fclose(file);
    return wrote == len;
}

// Opens a path, URL, or shell target with ShellExecuteW. Returns the raw
// ShellExecuteW status (values <= 32 are errors).
int pirsa_open_utf8(const char *target) {
    wchar_t *wide = pirsa_utf8_to_wide(target);
    if (!wide) {
        return 0;
    }
    HINSTANCE result = ShellExecuteW(NULL, L"open", wide, NULL, NULL, SW_SHOWNORMAL);
    free(wide);
    return (int)(INT_PTR)result;
}

// Enumerates shell:AppsFolder through COM and writes one line per item:
// `<display name>\t<parsing name>\n`. Returns the item count on success or a
// negative code on failure (-1 folder, -2 enumerator, -3 write).
int pirsa_scan_apps_folder(const char *out_path) {
    if (!out_path) {
        return -3;
    }
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    int should_uninit = (hr == S_OK || hr == S_FALSE);
    IShellItem *folder = NULL;
    IEnumShellItems *enumerator = NULL;
    char *buffer = NULL;
    size_t len = 0, cap = 0;
    int count = 0;
    int result = 0;

    hr = SHGetKnownFolderItem(
        &PIRSA_FOLDERID_AppsFolder, KF_FLAG_DEFAULT, NULL, &PIRSA_IID_IShellItem, (void **)&folder);
    if (FAILED(hr) || !folder) {
        result = -1;
        goto done;
    }
    hr = folder->lpVtbl->BindToHandler(
        folder, NULL, &PIRSA_BHID_EnumItems, &PIRSA_IID_IEnumShellItems, (void **)&enumerator);
    if (FAILED(hr) || !enumerator) {
        result = -2;
        goto done;
    }

    for (;;) {
        IShellItem *item = NULL;
        ULONG fetched = 0;
        hr = enumerator->lpVtbl->Next(enumerator, 1, &item, &fetched);
        if (FAILED(hr) || fetched == 0 || !item) {
            break;
        }
        PWSTR display = NULL;
        PWSTR parsing = NULL;
        if (SUCCEEDED(item->lpVtbl->GetDisplayName(item, SIGDN_NORMALDISPLAY, &display)) &&
            display &&
            SUCCEEDED(item->lpVtbl->GetDisplayName(
                item, SIGDN_DESKTOPABSOLUTEPARSING, &parsing)) &&
            parsing) {
            char *name = pirsa_wide_to_utf8(display);
            char *target = pirsa_wide_to_utf8(parsing);
            if (name && target) {
                for (char *p = name; *p; ++p) {
                    if (*p == '\t' || *p == '\n' || *p == '\r') {
                        *p = ' ';
                    }
                }
                for (char *p = target; *p; ++p) {
                    if (*p == '\t' || *p == '\n' || *p == '\r') {
                        *p = ' ';
                    }
                }
                size_t name_len = strlen(name);
                size_t target_len = strlen(target);
                size_t need = len + name_len + 1 + target_len + 1;
                if (need > cap) {
                    size_t next = cap ? cap : 4096;
                    while (next < need) {
                        next *= 2;
                    }
                    char *grown = (char *)realloc(buffer, next);
                    if (!grown) {
                        free(name);
                        free(target);
                        if (display) CoTaskMemFree(display);
                        if (parsing) CoTaskMemFree(parsing);
                        item->lpVtbl->Release(item);
                        result = -3;
                        goto done;
                    }
                    buffer = grown;
                    cap = next;
                }
                memcpy(buffer + len, name, name_len);
                len += name_len;
                buffer[len++] = '\t';
                memcpy(buffer + len, target, target_len);
                len += target_len;
                buffer[len++] = '\n';
                count++;
            }
            free(name);
            free(target);
        }
        if (display) CoTaskMemFree(display);
        if (parsing) CoTaskMemFree(parsing);
        item->lpVtbl->Release(item);
    }

    if (!pirsa_write_all(out_path, buffer ? buffer : "", len)) {
        result = -3;
    }

done:
    free(buffer);
    if (enumerator) enumerator->lpVtbl->Release(enumerator);
    if (folder) folder->lpVtbl->Release(folder);
    if (should_uninit) CoUninitialize();
    return result < 0 ? result : count;
}

// Length-delimited variant for callers that pass a byte slice instead of a
// NUL-terminated path (usable from worker threads without an arena).
int pirsa_scan_apps_folder_len(const char *path, size_t path_len) {
    if (!path || path_len == 0) {
        return -3;
    }
    char *copy = (char *)malloc(path_len + 1);
    if (!copy) {
        return -3;
    }
    memcpy(copy, path, path_len);
    copy[path_len] = '\0';
    int result = pirsa_scan_apps_folder(copy);
    free(copy);
    return result;
}

int pirsa_clipboard_sequence(void) {
    return (int)GetClipboardSequenceNumber();
}

// Reads clipboard Unicode text into a UTF-8 file at `out_path`.
// Returns 1 when text was written, 0 when the clipboard has no text, and a
// negative code on error.
int pirsa_clipboard_read_utf8(const char *out_path) {
    if (!out_path) {
        return -3;
    }
    if (!OpenClipboard(NULL)) {
        return -1;
    }
    int result = 0;
    HANDLE handle = GetClipboardData(CF_UNICODETEXT);
    if (handle) {
        const wchar_t *wide = (const wchar_t *)GlobalLock(handle);
        if (wide) {
            char *utf8 = pirsa_wide_to_utf8(wide);
            if (utf8) {
                if (pirsa_write_all(out_path, utf8, strlen(utf8))) {
                    result = 1;
                } else {
                    result = -3;
                }
                free(utf8);
            }
            GlobalUnlock(handle);
        }
    }
    CloseClipboard();
    return result;
}

// Replaces the clipboard with UTF-8 `text`; returns 1 on success.
int pirsa_clipboard_write_utf8(const char *text) {
    wchar_t *wide = pirsa_utf8_to_wide(text);
    if (!wide) {
        return 0;
    }
    size_t bytes = (wcslen(wide) + 1) * sizeof(wchar_t);
    HGLOBAL memory = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if (!memory) {
        free(wide);
        return 0;
    }
    void *locked = GlobalLock(memory);
    if (!locked) {
        GlobalFree(memory);
        free(wide);
        return 0;
    }
    memcpy(locked, wide, bytes);
    GlobalUnlock(memory);
    free(wide);

    if (!OpenClipboard(NULL)) {
        GlobalFree(memory);
        return 0;
    }
    EmptyClipboard();
    int ok = SetClipboardData(CF_UNICODETEXT, memory) != NULL;
    if (!ok) {
        GlobalFree(memory);
    }
    CloseClipboard();
    return ok;
}

// --- recursive directory watcher ---------------------------------------

#define PIRSA_WATCH_MAX_ROOTS 256
#define PIRSA_WATCH_QUEUE 1024

static HANDLE g_watch_handles[PIRSA_WATCH_MAX_ROOTS + 1];
static int g_watch_root_count = 0;
static HANDLE g_watch_thread = NULL;
static CRITICAL_SECTION g_watch_lock;
static int g_watch_lock_ready = 0;
static int g_watch_queue[PIRSA_WATCH_QUEUE];
static int g_watch_head = 0;
static int g_watch_tail = 0;
static volatile LONG g_watch_stopping = 0;

static DWORD WINAPI pirsa_watch_thread_proc(LPVOID param) {
    (void)param;
    while (!g_watch_stopping) {
        DWORD count = (DWORD)(g_watch_root_count + 1);
        DWORD wait = WaitForMultipleObjects(count, g_watch_handles, FALSE, 250);
        if (wait == WAIT_TIMEOUT) {
            continue;
        }
        if (wait == WAIT_OBJECT_0) {
            break;
        }
        if (wait > WAIT_OBJECT_0 && wait < WAIT_OBJECT_0 + count) {
            int root = (int)(wait - WAIT_OBJECT_0) - 1;
            EnterCriticalSection(&g_watch_lock);
            int next = (g_watch_tail + 1) % PIRSA_WATCH_QUEUE;
            if (next != g_watch_head) {
                g_watch_queue[g_watch_tail] = root;
                g_watch_tail = next;
            }
            LeaveCriticalSection(&g_watch_lock);
            FindNextChangeNotification(g_watch_handles[root + 1]);
        }
    }
    return 0;
}

void pirsa_watch_stop(void) {
    if (g_watch_thread) {
        g_watch_stopping = 1;
        if (g_watch_handles[0]) {
            SetEvent(g_watch_handles[0]);
        }
        DWORD wait = WaitForSingleObject(g_watch_thread, 5000);
        if (wait != WAIT_OBJECT_0) {
            // Keep the thread handle and its notifications alive until the
            // worker actually exits; closing them now would race the thread.
            return;
        }
        CloseHandle(g_watch_thread);
        g_watch_thread = NULL;
    }
    for (int i = 0; i < g_watch_root_count; ++i) {
        if (g_watch_handles[i + 1]) {
            FindCloseChangeNotification(g_watch_handles[i + 1]);
        }
        g_watch_handles[i + 1] = NULL;
    }
    g_watch_root_count = 0;
    if (g_watch_handles[0]) {
        CloseHandle(g_watch_handles[0]);
        g_watch_handles[0] = NULL;
    }
    g_watch_stopping = 0;
    g_watch_head = 0;
    g_watch_tail = 0;
}

// Adds one watch root. `recursive` controls whether the whole subtree is
// watched or only the directory itself. Returns the new root count (or 0 on
// failure to open that root).
int pirsa_watch_add_ex(const char *root_utf8, int recursive) {
    if (!g_watch_lock_ready) {
        InitializeCriticalSection(&g_watch_lock);
        g_watch_lock_ready = 1;
    }
    if (g_watch_root_count >= PIRSA_WATCH_MAX_ROOTS) {
        return g_watch_root_count;
    }
    wchar_t *wide = pirsa_utf8_to_wide(root_utf8);
    if (!wide) {
        return 0;
    }
    HANDLE handle = FindFirstChangeNotificationW(
        wide, recursive ? TRUE : FALSE,
        FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME |
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE);
    free(wide);
    if (handle == INVALID_HANDLE_VALUE || handle == NULL) {
        return 0;
    }
    g_watch_root_count++;
    g_watch_handles[g_watch_root_count] = handle;
    return g_watch_root_count;
}

int pirsa_watch_add(const char *root_utf8) {
    return pirsa_watch_add_ex(root_utf8, 1);
}

// Starts the watcher thread after roots have been added. Returns 1 when
// the thread is running.
int pirsa_watch_start(void) {
    if (g_watch_root_count == 0 || g_watch_thread) {
        return g_watch_thread != NULL;
    }
    if (!g_watch_lock_ready) {
        InitializeCriticalSection(&g_watch_lock);
        g_watch_lock_ready = 1;
    }
    g_watch_handles[0] = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!g_watch_handles[0]) {
        return 0;
    }
    g_watch_stopping = 0;
    g_watch_thread = CreateThread(NULL, 0, pirsa_watch_thread_proc, NULL, 0, NULL);
    if (!g_watch_thread) {
        CloseHandle(g_watch_handles[0]);
        g_watch_handles[0] = NULL;
        return 0;
    }
    return 1;
}

// Pops one changed root index, or -1 when nothing changed.
int pirsa_watch_poll(void) {
    if (!g_watch_lock_ready) {
        return -1;
    }
    int result = -1;
    EnterCriticalSection(&g_watch_lock);
    if (g_watch_head != g_watch_tail) {
        result = g_watch_queue[g_watch_head];
        g_watch_head = (g_watch_head + 1) % PIRSA_WATCH_QUEUE;
    }
    LeaveCriticalSection(&g_watch_lock);
    return result;
}
// --- tray shell thread, global hotkeys, single instance, folder picker ---

#define PIRSA_TRAY_CALLBACK (WM_APP + 1)
#define PIRSA_HOTKEY_REGISTER (WM_APP + 2)
#define PIRSA_HOTKEY_UNREGISTER (WM_APP + 3)
#define PIRSA_HOTKEY_UNREGISTER_ALL (WM_APP + 4)
#define PIRSA_EVENT_QUEUE 256
#define PIRSA_EVENT_OPEN 100
#define PIRSA_EVENT_SETTINGS 101
#define PIRSA_EVENT_QUIT 102

static HWND g_shell_hwnd = NULL;
static HANDLE g_shell_thread = NULL;
static HICON g_tray_icon = NULL;
static int g_tray_added = 0;
static int g_events[PIRSA_EVENT_QUEUE];
static int g_ev_head = 0;
static int g_ev_tail = 0;
static CRITICAL_SECTION g_ev_lock;
static int g_ev_lock_ready = 0;
static HANDLE g_instance_mutex = NULL;

static void pirsa_push_event(int event) {
    if (!g_ev_lock_ready) {
        return;
    }
    EnterCriticalSection(&g_ev_lock);
    int next = (g_ev_tail + 1) % PIRSA_EVENT_QUEUE;
    if (next != g_ev_head) {
        g_events[g_ev_tail] = event;
        g_ev_tail = next;
    }
    LeaveCriticalSection(&g_ev_lock);
}

static HICON pirsa_load_tray_icon(void) {
    HICON icon = NULL;
    wchar_t path[MAX_PATH];
    DWORD len = GetModuleFileNameW(NULL, path, MAX_PATH);
    if (len > 0 && len < MAX_PATH) {
        wchar_t *slash = wcsrchr(path, L'\\');
        if (slash) {
            static const wchar_t suffix[] = L"assets\\icon.ico";
            size_t base = (size_t)(slash - path) + 1;
            size_t suffix_len = sizeof(suffix) / sizeof(suffix[0]);
            if (base + suffix_len <= MAX_PATH) {
                CopyMemory(path + base, suffix, suffix_len * sizeof(wchar_t));
                icon = (HICON)LoadImageW(
                    NULL, path, IMAGE_ICON,
                    GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON),
                    LR_LOADFROMFILE);
            }
        }
    }
    if (!icon) {
        icon = (HICON)LoadImageW(
            NULL, L"assets\\icon.ico", IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON),
            LR_LOADFROMFILE);
    }
    if (!icon) {
        icon = LoadIconW(NULL, (LPCWSTR)IDI_APPLICATION);
    }
    return icon;
}

static LRESULT CALLBACK pirsa_shell_wndproc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    if (msg == WM_HOTKEY) {
        pirsa_push_event((int)wParam);
        return 0;
    }
    if (msg == PIRSA_TRAY_CALLBACK) {
        if (LOWORD(lParam) == WM_LBUTTONUP) {
            pirsa_push_event(PIRSA_EVENT_OPEN);
        } else if (LOWORD(lParam) == WM_RBUTTONUP) {
            POINT pt;
            GetCursorPos(&pt);
            HMENU menu = CreatePopupMenu();
            if (menu) {
                AppendMenuW(menu, MF_STRING, 1, L"Open Pirsa");
                AppendMenuW(menu, MF_STRING, 2, L"Settings");
                AppendMenuW(menu, MF_SEPARATOR, 0, NULL);
                AppendMenuW(menu, MF_STRING, 3, L"Quit");
                SetForegroundWindow(hwnd);
                int command = (int)TrackPopupMenu(
                    menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, NULL);
                DestroyMenu(menu);
                if (command == 1) {
                    pirsa_push_event(PIRSA_EVENT_OPEN);
                } else if (command == 2) {
                    pirsa_push_event(PIRSA_EVENT_SETTINGS);
                } else if (command == 3) {
                    pirsa_push_event(PIRSA_EVENT_QUIT);
                }
                PostMessageW(hwnd, WM_NULL, 0, 0);
            }
        }
        return 0;
    }
    if (msg == PIRSA_HOTKEY_REGISTER) {
        UINT mods = (UINT)(lParam & 0xFFFF);
        UINT vk = (UINT)((lParam >> 16) & 0xFFFF);
        int ok = RegisterHotKey(hwnd, (int)wParam, mods, vk) ? 1 : -(int)GetLastError();
        return ok;
    }
    if (msg == PIRSA_HOTKEY_UNREGISTER) {
        UnregisterHotKey(hwnd, (int)wParam);
        return 0;
    }
    if (msg == PIRSA_HOTKEY_UNREGISTER_ALL) {
        for (int id = 1; id < 64; ++id) {
            UnregisterHotKey(hwnd, id);
        }
        return 0;
    }
    if (msg == WM_CLOSE) {
        DestroyWindow(hwnd);
        return 0;
    }
    if (msg == WM_DESTROY) {
        if (g_tray_added) {
            NOTIFYICONDATAW nid;
            ZeroMemory(&nid, sizeof(nid));
            nid.cbSize = sizeof(nid);
            nid.hWnd = hwnd;
            nid.uID = 1;
            Shell_NotifyIconW(NIM_DELETE, &nid);
            g_tray_added = 0;
        }
        if (g_tray_icon) {
            DestroyIcon(g_tray_icon);
            g_tray_icon = NULL;
        }
        g_shell_hwnd = NULL;
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
}

static DWORD WINAPI pirsa_shell_thread_proc(LPVOID param) {
    (void)param;
    WNDCLASSW wc;
    ZeroMemory(&wc, sizeof(wc));
    wc.lpfnWndProc = pirsa_shell_wndproc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"PirsaBloodTrayWindow";
    RegisterClassW(&wc);
    HWND hwnd = CreateWindowExW(
        0, L"PirsaBloodTrayWindow", L"Pirsa", 0, 0, 0, 0, 0, NULL, NULL, wc.hInstance, NULL);
    if (!hwnd) {
        return 0;
    }
    g_shell_hwnd = hwnd;
    NOTIFYICONDATAW nid;
    ZeroMemory(&nid, sizeof(nid));
    nid.cbSize = sizeof(nid);
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = PIRSA_TRAY_CALLBACK;
    g_tray_icon = pirsa_load_tray_icon();
    nid.hIcon = g_tray_icon;
    lstrcpynW(nid.szTip, L"Pirsa", 63);
    g_tray_added = Shell_NotifyIconW(NIM_ADD, &nid) ? 1 : 0;
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    return 0;
}

// --- installed system font families -------------------------------------

typedef struct PirsaFontNames {
    char *data;
    size_t len;
    size_t cap;
} PirsaFontNames;

static int CALLBACK pirsa_enum_font_proc(
    const LOGFONTW *lf, const TEXTMETRICW *tm, DWORD type, LPARAM lparam
) {
    (void)tm;
    (void)type;
    if (!lf || !lf->lfFaceName[0] || lf->lfFaceName[0] == L'@') {
        return 1;
    }
    char *utf8 = pirsa_wide_to_utf8(lf->lfFaceName);
    if (!utf8) {
        return 1;
    }
    size_t ulen = strlen(utf8);
    if (ulen > 0) {
        PirsaFontNames *names = (PirsaFontNames *)lparam;
        size_t need = names->len + ulen + 1;
        if (need > names->cap) {
            size_t next = names->cap ? names->cap : 4096;
            while (next < need) {
                next *= 2;
            }
            char *grown = (char *)realloc(names->data, next);
            if (grown) {
                names->data = grown;
                names->cap = next;
            }
        }
        if (names->len + ulen + 1 <= names->cap) {
            memcpy(names->data + names->len, utf8, ulen);
            names->len += ulen;
            names->data[names->len++] = '\n';
        }
    }
    free(utf8);
    return 1;
}

// Enumerates installed Windows font families and writes one family name
// per UTF-8 line to `out_path`. Returns 1 on success, negative on failure.
int pirsa_list_system_fonts(const char *out_path) {
    if (!out_path) {
        return -2;
    }
    HDC dc = GetDC(NULL);
    if (!dc) {
        return -1;
    }
    LOGFONTW lf;
    ZeroMemory(&lf, sizeof(lf));
    lf.lfCharSet = DEFAULT_CHARSET;
    PirsaFontNames names = {0};
    EnumFontFamiliesExW(
        dc, &lf, (FONTENUMPROCW)pirsa_enum_font_proc, (LPARAM)&names, 0);
    ReleaseDC(NULL, dc);
    int ok = pirsa_write_all(out_path, names.data ? names.data : "", names.len);
    free(names.data);
    return ok ? 1 : -3;
}

// Custom theme-drawn title bar metrics in logical points; keep in sync with
// `TITLEBAR_H` and the close button width in src/gui.blood.
#define PIRSA_TITLEBAR_PT 36
#define PIRSA_TITLEBAR_CONTROLS_PT 44

static HWND g_pirsa_framed_hwnd = NULL;
static WNDPROC g_pirsa_prev_proc = NULL;
static int g_pirsa_key_record = 0;

// While the Settings keybindings recorder is listening, translate Windows
// Alt+printable WM_SYSKEYDOWN messages into WM_CHAR so pkg/ui can route them
// to the focused recorder node. Ctrl/Win chords and named keys already reach
// pkg/ui through its own WM_KEYDOWN path.
static int pirsa_record_alt_char(UINT vk, LPARAM lp, UINT *out_ch) {
    if (!g_pirsa_key_record || !out_ch) {
        return 0;
    }
    if (((uintptr_t)lp >> 30) & 1u) {
        return 0;
    }
    int alt = (GetKeyState(VK_MENU) & 0x8000) != 0;
    int ctrl = (GetKeyState(VK_CONTROL) & 0x8000) != 0;
    int win = ((GetKeyState(VK_LWIN) | GetKeyState(VK_RWIN)) & 0x8000) != 0;
    if (!alt || ctrl || win) {
        return 0;
    }
    UINT ch = 0;
    if (vk >= 'A' && vk <= 'Z') {
        ch = vk + 32u;
    } else if (vk >= '0' && vk <= '9') {
        ch = vk;
    } else {
        UINT mapped = MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) & 0xFFFFu;
        if (mapped >= 'A' && mapped <= 'Z') {
            mapped += 32u;
        }
        if (mapped >= 32u && mapped < 0xF700u) {
            ch = mapped;
        }
    }
    if (ch == 0u) {
        return 0;
    }
    *out_ch = ch;
    return 1;
}

// Subclasses the pkg/ui main window so the app-drawn title bar can be dragged
// like a native caption; window control buttons on the right stay clickable.
static LRESULT CALLBACK pirsa_custom_wndproc(
    HWND hwnd, UINT msg, WPARAM wp, LPARAM lp
) {
    if (hwnd == g_pirsa_framed_hwnd && msg == WM_SYSKEYDOWN) {
        UINT ch = 0;
        if (pirsa_record_alt_char((UINT)wp, lp, &ch)) {
            SendMessageW(hwnd, WM_CHAR, (WPARAM)ch, lp);
            return 0;
        }
    }
    if (hwnd == g_pirsa_framed_hwnd && msg == WM_NCHITTEST) {
        POINT pt;
        pt.x = (short)LOWORD(lp);
        pt.y = (short)HIWORD(lp);
        RECT wr;
        if (GetWindowRect(hwnd, &wr)) {
            UINT dpi = GetDpiForWindow(hwnd);
            if (dpi < 48u) {
                dpi = 96u;
            }
            LONG title_h = MulDiv(PIRSA_TITLEBAR_PT, (int)dpi, 96);
            LONG controls_w = MulDiv(PIRSA_TITLEBAR_CONTROLS_PT, (int)dpi, 96);
            LONG rx = pt.x - wr.left;
            LONG ry = pt.y - wr.top;
            LONG ww = wr.right - wr.left;
            if (ry >= 0 && ry < title_h && rx >= 0 && rx < ww - controls_w) {
                return HTCAPTION;
            }
        }
    }
    if (msg == WM_NCLBUTTONDBLCLK && wp == HTCAPTION) {
        return 0;
    }
    WNDPROC prev = g_pirsa_prev_proc;
    if (hwnd == g_pirsa_framed_hwnd) {
        if (msg == WM_NCDESTROY) {
            g_pirsa_framed_hwnd = NULL;
            g_pirsa_prev_proc = NULL;
        }
        if (prev) {
            return CallWindowProcW(prev, hwnd, msg, wp, lp);
        }
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// Replaces the native Windows title bar with the app-drawn themed one.
static void pirsa_apply_custom_frame(HWND hwnd) {
    if (!hwnd || hwnd == g_pirsa_framed_hwnd) {
        return;
    }
    LONG_PTR style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    style &= ~(LONG_PTR)(WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX
        | WS_MAXIMIZEBOX | WS_SYSMENU);
    style |= (LONG_PTR)(WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX);
    SetWindowLongPtrW(hwnd, GWL_STYLE, style);
    LONG_PTR ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    // Launcher-style tool window: never show a taskbar or Alt+Tab button.
    ex_style &= ~(LONG_PTR)(WS_EX_APPWINDOW | WS_EX_TOOLWINDOW);
    ex_style |= (LONG_PTR)WS_EX_TOOLWINDOW;
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
    WNDPROC prev = (WNDPROC)SetWindowLongPtrW(
        hwnd, GWLP_WNDPROC, (LONG_PTR)pirsa_custom_wndproc);
    if (prev) {
        g_pirsa_prev_proc = prev;
        g_pirsa_framed_hwnd = hwnd;
    }
    SetWindowPos(
        hwnd, NULL, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}

// Enables/disables Alt+printable chord translation used by the Settings
// keybinding recorder; also ensures the main window is subclassed.
void pirsa_set_key_record(int enabled) {
    g_pirsa_key_record = enabled != 0;
    if (g_pirsa_key_record) {
        HWND hwnd = FindWindowW(L"BloodUiWindowClass", L"Pirsa");
        if (hwnd) {
            pirsa_apply_custom_frame(hwnd);
        }
    }
}

// Picks the monitor under the current foreground window (where the hotkey
// was pressed), falling back to the monitor the Pirsa window is on.
static HMONITOR pirsa_target_monitor(HWND hwnd) {
    HWND foreground = GetForegroundWindow();
    if (foreground) {
        HMONITOR monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        if (monitor) {
            return monitor;
        }
    }
    return MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
}

// Centers `hwnd` inside the work area of `monitor`, keeping its size. Mirrors
// the Rust app's rule of centering on the monitor under the foreground window.
static void pirsa_center_hwnd_on(HWND hwnd, HMONITOR monitor) {
    if (!hwnd) {
        return;
    }
    RECT rect;
    if (!GetWindowRect(hwnd, &rect)) {
        return;
    }
    LONG width = rect.right - rect.left;
    LONG height = rect.bottom - rect.top;
    if (width <= 0 || height <= 0) {
        return;
    }
    if (!monitor) {
        monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    }
    if (!monitor) {
        return;
    }
    MONITORINFO info;
    ZeroMemory(&info, sizeof(info));
    info.cbSize = sizeof(info);
    if (!GetMonitorInfoW(monitor, &info)) {
        return;
    }
    const RECT *work = &info.rcWork;
    LONG work_w = work->right - work->left;
    LONG work_h = work->bottom - work->top;
    LONG x = work->left + (work_w - width) / 2;
    LONG y = work->top + (work_h - height) / 2;
    SetWindowPos(
        hwnd, NULL, x, y, 0, 0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}

static void pirsa_center_hwnd(HWND hwnd) {
    if (!hwnd) {
        return;
    }
    pirsa_center_hwnd_on(hwnd, pirsa_target_monitor(hwnd));
}

// Theme corner radius for the main window, in logical points. The rounded
// window region is rebuilt for the current size and DPI on resize.
static HWND g_pirsa_region_hwnd = NULL;
static int g_pirsa_corner_pt = -1;

// Disables DWM's own corner rounding and Mica backdrop so the rounded window
// region clips to real transparency instead of showing a dark square behind
// the corners.
static void pirsa_prepare_transparent_corners(HWND hwnd) {
    if (!hwnd) {
        return;
    }
    int preference = DWMWCP_DONOTROUND;
    (void)DwmSetWindowAttribute(
        hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &preference, sizeof(preference));
    int backdrop = DWMSBT_NONE;
    (void)DwmSetWindowAttribute(
        hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, sizeof(backdrop));
}

static void pirsa_update_window_region(HWND hwnd) {
    if (!hwnd) {
        return;
    }
    pirsa_prepare_transparent_corners(hwnd);
    if (g_pirsa_corner_pt <= 0) {
        SetWindowRgn(hwnd, NULL, TRUE);
        return;
    }
    RECT wr;
    if (!GetWindowRect(hwnd, &wr)) {
        return;
    }
    LONG w = wr.right - wr.left;
    LONG h = wr.bottom - wr.top;
    if (w <= 0 || h <= 0) {
        return;
    }
    UINT dpi = GetDpiForWindow(hwnd);
    if (dpi < 48u) {
        dpi = 96u;
    }
    LONG r = MulDiv(g_pirsa_corner_pt, (int)dpi, 96);
    LONG max_r = (w < h ? w : h) / 2;
    if (r > max_r) {
        r = max_r;
    }
    if (r <= 0) {
        SetWindowRgn(hwnd, NULL, TRUE);
        return;
    }
    HRGN rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, (int)(r * 2), (int)(r * 2));
    if (!rgn) {
        return;
    }
    if (!SetWindowRgn(hwnd, rgn, TRUE)) {
        DeleteObject(rgn);
    }
}

// Sets the main window's corner radius to the selected theme preset (logical
// points: 0 square, 4 small, 8 medium, 12 large), clipped with a window
// region so every preset stays visually distinct.
int pirsa_set_window_corner(int radius_pt) {
    if (radius_pt < 0) {
        radius_pt = 0;
    }
    if (radius_pt > 64) {
        radius_pt = 64;
    }
    HWND hwnd = FindWindowW(L"BloodUiWindowClass", L"Pirsa");
    if (!hwnd) {
        return 0;
    }
    if (hwnd == g_pirsa_region_hwnd && radius_pt == g_pirsa_corner_pt) {
        return 1;
    }
    g_pirsa_region_hwnd = hwnd;
    g_pirsa_corner_pt = radius_pt;
    pirsa_update_window_region(hwnd);
    return 1;
}

// Resizes, re-centers, and re-rounds the main pkg/ui window to the given
// logical point size.
int pirsa_resize_window(int w_pt, int h_pt) {
    if (w_pt <= 0 || h_pt <= 0) {
        return 0;
    }
    HWND hwnd = FindWindowW(L"BloodUiWindowClass", L"Pirsa");
    if (!hwnd) {
        return 0;
    }
    pirsa_apply_custom_frame(hwnd);
    HDC dc = GetDC(hwnd);
    int dpi = dc ? GetDeviceCaps(dc, LOGPIXELSX) : 96;
    if (dc) {
        ReleaseDC(hwnd, dc);
    }
    if (dpi <= 0) {
        dpi = 96;
    }
    LONG pw = (LONG)(((LONGLONG)w_pt * dpi + 48) / 96);
    LONG ph = (LONG)(((LONGLONG)h_pt * dpi + 48) / 96);
    RECT rect = {0, 0, pw, ph};
    DWORD style = (DWORD)GetWindowLongPtrW(hwnd, GWL_STYLE);
    DWORD ex_style = (DWORD)GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    AdjustWindowRectEx(&rect, style, FALSE, ex_style);
    SetWindowPos(
        hwnd, NULL, 0, 0, rect.right - rect.left, rect.bottom - rect.top,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    pirsa_center_hwnd(hwnd);
    pirsa_update_window_region(hwnd);
    return 1;
}

// Returns the local date of an epoch timestamp packed as YYYYMMDD, or 0.
long long pirsa_local_date(long long epoch_secs) {
    if (epoch_secs <= 0) {
        return 0;
    }
    LONGLONG ticks = (epoch_secs + 11644473600LL) * 10000000LL;
    FILETIME utc;
    utc.dwLowDateTime = (DWORD)(ticks & 0xFFFFFFFFLL);
    utc.dwHighDateTime = (DWORD)((unsigned long long)ticks >> 32);
    FILETIME local;
    SYSTEMTIME st;
    if (!FileTimeToLocalFileTime(&utc, &local) ||
        !FileTimeToSystemTime(&local, &st)) {
        return 0;
    }
    return (long long)st.wYear * 10000LL + (long long)st.wMonth * 100LL +
           (long long)st.wDay;
}

// Brings the main pkg/ui window (class BloodUiWindowClass) to the foreground
// and restores it if minimized. Returns 1 when the window was found.
int pirsa_focus_window(void) {
    HWND hwnd = FindWindowW(L"BloodUiWindowClass", L"Pirsa");
    if (!hwnd) {
        return 0;
    }
    pirsa_apply_custom_frame(hwnd);
    pirsa_prepare_transparent_corners(hwnd);
    HMONITOR monitor = pirsa_target_monitor(hwnd);
    if (IsIconic(hwnd)) {
        ShowWindow(hwnd, SW_RESTORE);
    }
    HWND fg = GetForegroundWindow();
    DWORD fg_tid = fg ? GetWindowThreadProcessId(fg, NULL) : 0;
    DWORD cur_tid = GetCurrentThreadId();
    if (fg_tid && fg_tid != cur_tid) {
        AttachThreadInput(cur_tid, fg_tid, TRUE);
    }
    ShowWindow(hwnd, SW_SHOW);
    pirsa_center_hwnd_on(hwnd, monitor);
    SetWindowPos(
        hwnd, HWND_TOPMOST, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    SetWindowPos(
        hwnd, HWND_NOTOPMOST, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd);
    SetActiveWindow(hwnd);
    SetFocus(hwnd);
    if (fg_tid && fg_tid != cur_tid) {
        AttachThreadInput(cur_tid, fg_tid, FALSE);
    }
    return 1;
}

// Starts the tray icon + hidden message window thread. Returns 1 when the
// hidden window is ready.
int pirsa_shell_start(void) {
    if (g_shell_thread) {
        return 1;
    }
    if (!g_ev_lock_ready) {
        InitializeCriticalSection(&g_ev_lock);
        g_ev_lock_ready = 1;
    }
    g_shell_thread = CreateThread(NULL, 0, pirsa_shell_thread_proc, NULL, 0, NULL);
    if (!g_shell_thread) {
        return 0;
    }
    for (int i = 0; i < 400 && !g_shell_hwnd; ++i) {
        Sleep(5);
    }
    return g_shell_hwnd != NULL;
}

void pirsa_shell_stop(void) {
    if (g_shell_hwnd) {
        PostMessageW(g_shell_hwnd, WM_CLOSE, 0, 0);
    }
    if (g_shell_thread) {
        DWORD wait = WaitForSingleObject(g_shell_thread, 5000);
        if (wait != WAIT_OBJECT_0) {
            // The tray thread is still unwinding; leave its handles and state
            // intact rather than closing them underneath it.
            return;
        }
        CloseHandle(g_shell_thread);
        g_shell_thread = NULL;
    }
    g_shell_hwnd = NULL;
    g_ev_head = 0;
    g_ev_tail = 0;
}

// Pops one shell event: hotkey action id (1..63), tray Open=100,
// Settings=101, Quit=102, or -1 when none.
int pirsa_shell_poll(void) {
    if (!g_ev_lock_ready) {
        return -1;
    }
    int result = -1;
    EnterCriticalSection(&g_ev_lock);
    if (g_ev_head != g_ev_tail) {
        result = g_events[g_ev_head];
        g_ev_head = (g_ev_head + 1) % PIRSA_EVENT_QUEUE;
    }
    LeaveCriticalSection(&g_ev_lock);
    return result;
}

int pirsa_hotkey_register(int id, unsigned int mods, unsigned int vk) {
    if (!g_shell_hwnd) {
        return 0;
    }
    LPARAM lp = (LPARAM)(((vk & 0xFFFF) << 16) | (mods & 0xFFFF));
    return (int)SendMessageW(g_shell_hwnd, PIRSA_HOTKEY_REGISTER, (WPARAM)id, lp);
}

void pirsa_hotkey_unregister(int id) {
    if (g_shell_hwnd) {
        SendMessageW(g_shell_hwnd, PIRSA_HOTKEY_UNREGISTER, (WPARAM)id, 0);
    }
}

void pirsa_hotkey_unregister_all(void) {
    if (g_shell_hwnd) {
        SendMessageW(g_shell_hwnd, PIRSA_HOTKEY_UNREGISTER_ALL, 0, 0);
    }
}

// Whether a GUI instance currently owns the single-instance mutex.
int pirsa_gui_running(void) {
    HANDLE mutex = OpenMutexW(SYNCHRONIZE, FALSE, L"Local\\PirsaBloodPortSingleton");
    if (!mutex) {
        return 0;
    }
    CloseHandle(mutex);
    return 1;
}

// Claims the per-session single-instance mutex. Returns 1 for the first
// instance, 0 when another instance already owns it (and wakes its tray
// window with an Open event).
int pirsa_single_instance_claim(void) {
    g_instance_mutex = CreateMutexW(NULL, TRUE, L"Local\\PirsaBloodPortSingleton");
    if (!g_instance_mutex) {
        return 1;
    }
    if (GetLastError() == ERROR_ALREADY_EXISTS) {
        HWND existing = FindWindowW(L"PirsaBloodTrayWindow", NULL);
        if (existing) {
            PostMessageW(existing, PIRSA_TRAY_CALLBACK, 0, WM_LBUTTONUP);
        }
        CloseHandle(g_instance_mutex);
        g_instance_mutex = NULL;
        return 0;
    }
    return 1;
}

static const CLSID PIRSA_CLSID_FileOpenDialog = {
    0xdc1c5a9c, 0xe88a, 0x4dde, {0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7}};
static const IID PIRSA_IID_IFileOpenDialog = {
    0xd57c7288, 0xd4ad, 0x4768, {0xbe, 0x02, 0x9d, 0x96, 0x95, 0x32, 0xd9, 0x60}};

// Shows the native folder picker. Writes the chosen folder path (UTF-8) to
// `out_path`. Returns 1 when picked, 0 when cancelled, negative on error.
int pirsa_pick_folder(const char *out_path) {
    if (!out_path) {
        return -2;
    }
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    int uninit = SUCCEEDED(hr);
    IFileOpenDialog *dialog = NULL;
    IShellItem *item = NULL;
    int result = 0;
    hr = CoCreateInstance(
        &PIRSA_CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER,
        &PIRSA_IID_IFileOpenDialog, (void **)&dialog);
    if (FAILED(hr) || !dialog) {
        result = -1;
        goto done;
    }
    DWORD options = 0;
    dialog->lpVtbl->GetOptions(dialog, &options);
    dialog->lpVtbl->SetOptions(dialog, options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
    HWND owner = FindWindowW(L"BloodUiWindowClass", L"Pirsa");
    hr = dialog->lpVtbl->Show(dialog, owner);
    if (FAILED(hr)) {
        result = 0;
        goto done;
    }
    hr = dialog->lpVtbl->GetResult(dialog, &item);
    if (FAILED(hr) || !item) {
        result = -1;
        goto done;
    }
    PWSTR path = NULL;
    hr = item->lpVtbl->GetDisplayName(item, SIGDN_FILESYSPATH, &path);
    if (SUCCEEDED(hr) && path) {
        char *utf8 = pirsa_wide_to_utf8(path);
        if (utf8) {
            result = pirsa_write_all(out_path, utf8, strlen(utf8)) ? 1 : -2;
            free(utf8);
        }
        CoTaskMemFree(path);
    }
done:
    if (item) item->lpVtbl->Release(item);
    if (dialog) dialog->lpVtbl->Release(dialog);
    if (uninit) CoUninitialize();
    return result;
}