"""Launch release/KitBW-Setup-x64.exe interactively, capture Welcome and Completion screens via PrintWindow,
then cleanly uninstall the test installation.
"""
import ctypes
import ctypes.wintypes as wt
import os
import subprocess
import time
from pathlib import Path
from PIL import Image

ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
u = ctypes.windll.user32
gdi = ctypes.windll.gdi32

OUT = Path(__file__).resolve().parent
SETUP = OUT.parent / "release" / "KitBW-Setup-x64.exe"
UNINST = Path(os.environ["LOCALAPPDATA"]) / "Programs" / "KitBW" / "unins000.exe"


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wt.DWORD),
        ("biWidth", wt.LONG),
        ("biHeight", wt.LONG),
        ("biPlanes", wt.WORD),
        ("biBitCount", wt.WORD),
        ("biCompression", wt.DWORD),
        ("biSizeImage", wt.DWORD),
        ("biXPelsPerMeter", wt.LONG),
        ("biYPelsPerMeter", wt.LONG),
        ("biClrUsed", wt.DWORD),
        ("biClrImportant", wt.DWORD),
    ]


class BITMAPINFO(ctypes.Structure):
    _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", wt.DWORD * 3)]


def print_win(hwnd, path):
    wr = wt.RECT()
    u.GetWindowRect(hwnd, ctypes.byref(wr))
    w, h = max(1, wr.right - wr.left), max(1, wr.bottom - wr.top)
    hdc = u.GetWindowDC(hwnd)
    mem = gdi.CreateCompatibleDC(hdc)
    bmp = gdi.CreateCompatibleBitmap(hdc, w, h)
    old = gdi.SelectObject(mem, bmp)
    u.PrintWindow(hwnd, mem, 2)
    bmi = BITMAPINFO()
    bmi.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bmi.bmiHeader.biWidth = w
    bmi.bmiHeader.biHeight = -h
    bmi.bmiHeader.biPlanes = 1
    bmi.bmiHeader.biBitCount = 32
    buf = (ctypes.c_ubyte * (w * h * 4))()
    gdi.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bmi), 0)
    gdi.SelectObject(mem, old)
    gdi.DeleteObject(bmp)
    gdi.DeleteDC(mem)
    u.ReleaseDC(hwnd, hdc)
    Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB").save(path)


def find_wizard():
    res = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(h, _):
        if not u.IsWindowVisible(h):
            return True
        b = ctypes.create_unicode_buffer(128)
        u.GetClassNameW(h, b, 128)
        if b.value == "TWizardForm":
            res.append(h)
        return True

    u.EnumWindows(cb, 0)
    return res[0] if res else None


def find_button_by_text(parent, needle):
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(ch, _):
        buf = ctypes.create_unicode_buffer(128)
        u.GetWindowTextW(ch, buf, 128)
        t = buf.value.replace("&", "").strip().lower()
        if t == needle.lower():
            found.append(ch)
        return True

    u.EnumChildWindows(parent, cb, 0)
    return found[0] if found else None


def click_btn(btn):
    u.PostMessageW(btn, 0x00F5, 0, 0)  # BM_CLICK


def main():
    p = subprocess.Popen([str(SETUP)])
    try:
        wiz = None
        for _ in range(50):
            wiz = find_wizard()
            if wiz:
                break
            time.sleep(0.15)
        if not wiz:
            print("Wizard window not found")
            return
        time.sleep(0.6)
        print_win(wiz, OUT / "wizard_welcome.png")
        print("Captured wizard_welcome.png")

        # Click Next -> Dir -> Tasks -> Install -> Finish
        for _ in range(6):
            btn = find_button_by_text(wiz, "Next") or find_button_by_text(wiz, "Next >") or find_button_by_text(wiz, "Install")
            if btn and u.IsWindowVisible(btn):
                click_btn(btn)
                time.sleep(0.55)
            fin = find_button_by_text(wiz, "Finish")
            if fin and u.IsWindowVisible(fin):
                break

        # Wait up to 15s for Finish page
        for _ in range(30):
            fin = find_button_by_text(wiz, "Finish")
            if fin and u.IsWindowVisible(fin):
                break
            time.sleep(0.5)
        time.sleep(0.5)
        print_win(wiz, OUT / "wizard_complete.png")
        print("Captured wizard_complete.png")

        # Uncheck "Launch KitBW" or just kill wizard cleanly without launching browser
        u.PostMessageW(wiz, 0x0010, 0, 0)
        time.sleep(0.4)
        p.kill()
    finally:
        if p.poll() is None:
            p.kill()
        if UNINST.exists():
            subprocess.run(
                [str(UNINST), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
                check=False,
            )


if __name__ == "__main__":
    main()
