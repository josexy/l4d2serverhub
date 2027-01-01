"""Exercise only freshly launched sandbox processes on an interactive Windows desktop."""
import argparse
import ctypes as c
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument("--exe", type=Path, default=Path("target/debug/l4d2-server-hub.exe"))
args = parser.parse_args()
exe = args.exe.resolve(strict=True)
ui = c.WinDLL("user32", use_last_error=True)
ui.SetProcessDpiAwarenessContext(c.c_void_p(-4))
callback = c.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
ui.SendMessageW.restype = c.c_ssize_t
ui.SendMessageW.argtypes = (wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)
ui.GetMenuStringW.argtypes = (wt.HMENU, wt.UINT, wt.LPWSTR, c.c_int, wt.UINT)
ui.GetMenuItemID.argtypes = (wt.HMENU, c.c_int)
ui.GetMenuItemID.restype = wt.UINT


def wait(check, what, timeout=6):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(0.04)
    raise AssertionError("Timed out waiting for " + what)


def windows(pid):
    found = {}

    @callback
    def collect(hwnd, _):
        owner = wt.DWORD()
        ui.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid:
            name = c.create_unicode_buffer(256)
            ui.GetClassNameW(hwnd, name, len(name))
            found[name.value] = hwnd
        return True

    ui.EnumWindows(collect, 0)
    return found


def post(p, hwnd, msg, wparam=0, lparam=0):
    assert p.poll() is None and hwnd in windows(p.pid).values(), "Window is not owned by the test"
    assert ui.PostMessageW(hwnd, msg, wparam, lparam), c.WinError(c.get_last_error())


def rect(hwnd):
    r = wt.RECT()
    assert ui.GetWindowRect(hwnd, c.byref(r))
    return [r.left, r.top, r.right - r.left, r.bottom - r.top]


def start(root, *flags):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GPUI_KIT_DRIVER")}
    return subprocess.Popen(
        [exe, "--sandbox", f"--sandbox-dir={root}", *flags],
        cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL
    )


def visible_main(p):
    def visible():
        assert p.poll() is None, f"Unexpected exit {p.returncode}"
        hwnd = windows(p.pid).get("Zed::Window")
        return hwnd if hwnd and ui.IsWindowVisible(hwnd) and not ui.IsIconic(hwnd) else None
    return wait(visible, "main window", 18)


def menu(p, tray, which):
    # tray-icon 0.23.1 forwards WM_RBUTTONUP through its hidden top-level window.
    post(p, tray, 6002, 0, 0x205)
    menu_window = wait(lambda: windows(p.pid).get("#32768"), "tray menu")
    native = ui.SendMessageW(menu_window, 0x1E1, 0, 0)  # MN_GETHMENU
    assert native
    labels = []
    for index in range(2):
        label = c.create_unicode_buffer(128)
        assert ui.GetMenuStringW(native, index, label, len(label), 0x400)
        labels.append(label.value)
    print("Menu", labels, flush=True)
    selected = ui.GetMenuItemID(native, which)
    assert selected not in (0, 0xffffffff)
    post(p, tray, 0x1F)  # close menu tracking before activating the selected command
    wait(lambda: "#32768" not in windows(p.pid), "menu dismissal")
    post(p, tray, 0x111, selected)
    return labels

def cleanup(p):
    if p.poll() is None:
        p.terminate()
        p.wait(5)


def exercise(root):
    state = root / "window-placement.json"
    p = start(root)
    try:
        wait(lambda: any(k.endswith("-sic") for k in windows(p.pid)), "instance guard")
        second = start(root)
        try:
            assert second.wait(8) == 0
        finally:
            cleanup(second)
        main = visible_main(p)
        time.sleep(0.35)
        print("Startup and simultaneous activation", rect(main), flush=True)
        tray = wait(lambda: windows(p.pid).get("tray_icon_app"), "tray registration")
        post(p, main, 0x10)  # WM_CLOSE
        wait(lambda: not ui.IsWindowVisible(main), "hide to tray")
        assert p.poll() is None
        post(p, tray, 6002, 0, 0x202)  # WM_LBUTTONUP
        assert visible_main(p) == main
        print("Tray left click restored the original HWND", flush=True)
        post(p, main, 0x10)
        wait(lambda: not ui.IsWindowVisible(main), "hide before relaunch")
        second = start(root)
        try:
            assert second.wait(8) == 0
        finally:
            cleanup(second)
        assert visible_main(p) == main
        print("Second process restored the original HWND", flush=True)
        post(p, main, 0x10)
        wait(lambda: not ui.IsWindowVisible(main), "hide before menu")
        labels = menu(p, tray, 0)
        assert visible_main(p) == main
        assert labels in (["打开主界面", "退出"], ["Open Main Window", "Quit"])
        assert ui.SetWindowPos(main, 0, 107, 113, 1300, 950, 0x14)
        time.sleep(0.45)
        normal = rect(main)
        post(p, main, 0x112, 0xf030)  # maximize
        wait(lambda: ui.IsZoomed(main), "maximize")
        time.sleep(0.3)
        menu(p, tray, 1)
        assert p.wait(8) == 0
        saved = json.loads(state.read_text(encoding="utf-8"))
        print("Normal bounds", normal, "persisted", saved, flush=True)
        assert saved["maximized"] and saved["scale"] > 0
    finally:
        cleanup(p)
    p = start(root, "--no-tray")
    try:
        main = visible_main(p)
        wait(lambda: ui.IsZoomed(main), "restore maximization")
        assert "tray_icon_app" not in windows(p.pid)
        post(p, main, 0x112, 0xf120)  # restore
        wait(lambda: not ui.IsZoomed(main), "restore normal window")
        time.sleep(0.35)
        restored = rect(main)
        print("Restart and restore", restored, flush=True)
        assert max(abs(a-b) for a,b in zip(normal, restored)) <= 16
        post(p, main, 0x10)
        assert p.wait(8) == 0
        assert not json.loads(state.read_text(encoding="utf-8"))["maximized"]
        assert (root / "l4d2-server-hub.backup.sqlite").is_file()
        print("No-tray close, fresh backup, process exit OK", flush=True)
    finally:
        cleanup(p)


with tempfile.TemporaryDirectory(prefix="hub-shell-") as scratch:
    root = Path(scratch)
    (root / ".l4d2-sandbox").touch()
    exercise(root)
