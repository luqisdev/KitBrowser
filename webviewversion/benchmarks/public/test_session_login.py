import argparse
import ctypes
import http.server
import json
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

user32 = ctypes.windll.user32
WM_LBUTTONDOWN = 0x0201
WM_LBUTTONUP = 0x0202
WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
VK_RETURN = 0x0D


def find_main_hwnd(pid: int, timeout: float = 10.0) -> int:
    hwnd_found = []
    EnumWindowsProc = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)

    def cb(hwnd, _lp):
        proc_id = ctypes.c_ulong()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(proc_id))
        if proc_id.value == pid and user32.IsWindowVisible(hwnd):
            cls = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(hwnd, cls, 64)
            if "kitbw" in cls.value.lower():
                hwnd_found.append(hwnd)
                return False
        return True

    deadline = time.time() + timeout
    while time.time() < deadline:
        hwnd_found.clear()
        user32.EnumWindows(EnumWindowsProc(cb), 0)
        if hwnd_found:
            return hwnd_found[0]
        time.sleep(0.1)
    return 0


def navigate_via_address_bar(hwnd: int, url: str):
    addr = user32.GetDlgItem(hwnd, 1001)
    user32.SendMessageW(addr, 0x000C, 0, ctypes.c_wchar_p(url))
    time.sleep(0.05)
    user32.PostMessageW(addr, WM_KEYDOWN, VK_RETURN, 0)
    time.sleep(0.05)
    user32.PostMessageW(addr, WM_KEYUP, VK_RETURN, 0)


def click_at(hwnd: int, x: int, y: int):
    lp = ((y & 0xFFFF) << 16) | (x & 0xFFFF)
    user32.PostMessageW(hwnd, WM_LBUTTONDOWN, 1, lp)
    time.sleep(0.05)
    user32.PostMessageW(hwnd, WM_LBUTTONUP, 0, lp)
    time.sleep(0.15)


def read_jsonl(path: Path):
    if not path.exists():
        return []
    out = []
    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            out.append(json.loads(line))
        except Exception:
            pass
    return out


def wait_for_event(log_path: Path, event_name: str, min_count: int = 1, timeout: float = 15.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        evs = [e for e in read_jsonl(log_path) if e.get("event") == event_name]
        if len(evs) >= min_count:
            return evs
        time.sleep(0.15)
    return [e for e in read_jsonl(log_path) if e.get("event") == event_name]


def run_login_flows(exe_path: str):
    auth_checks = []

    class AuthHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            if self.path.startswith("/login"):
                body = b"<!doctype html><html><title>LoggedIn</title><body><h1>Logged in</h1></body></html>"
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.send_header("Set-Cookie", "sid=kitbrowser_session_ok; HttpOnly; Path=/; SameSite=Lax")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif self.path.startswith("/protected"):
                cookie = self.headers.get("Cookie", "")
                ok = "sid=kitbrowser_session_ok" in cookie
                tag = self.path.split("tag=")[-1] if "tag=" in self.path else "check"
                auth_checks.append({"tag": tag, "status": 200 if ok else 401, "authenticated": ok})
                body = (b"AUTH_OK" if ok else b"AUTH_FAIL")
                self.send_response(200 if ok else 401)
                self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            else:
                self.send_response(404)
                self.end_headers()

    class OtherHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            body = b"<!doctype html><html><title>OtherSite</title><body><p>Other</p></body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    srv = socketserver.TCPServer(("127.0.0.1", 0), AuthHandler)
    srv2 = socketserver.TCPServer(("127.0.0.1", 0), OtherHandler)
    port = srv.server_address[1]
    port2 = srv2.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    threading.Thread(target=srv2.serve_forever, daemon=True).start()

    work_dir = Path(tempfile.mkdtemp(prefix="kitbrowser_login_test_"))
    prof = work_dir / "profile"
    prof.mkdir(parents=True, exist_ok=True)
    log_path = work_dir / "events.jsonl"

    proc = subprocess.Popen([exe_path, "--profile-dir", str(prof), "--bench-log", str(log_path)])
    try:
        hwnd = find_main_hwnd(proc.pid)
        if hwnd == 0:
            raise RuntimeError("Main browser window did not appear")
        cr = (ctypes.c_long * 4)()

        # Navigate to /login and verify initial /protected
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/login")
        wait_for_event(log_path, "navigation_completed", min_count=1)
        time.sleep(0.3)

        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/protected?tag=initial")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.3)

        # Flow 1: Switch to a blank tab and return
        click_at(hwnd, 419, 19)
        time.sleep(0.5)
        click_at(hwnd, 200, 19)
        time.sleep(0.5)
        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/protected?tag=flow1_blank")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.3)

        # Flow 2: Switch to another loaded site and return
        click_at(hwnd, 450, 19)
        time.sleep(0.3)
        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://localhost:{port2}/other")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.5)
        click_at(hwnd, 200, 19)
        time.sleep(0.5)
        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/protected?tag=flow2_other_site")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.3)

        # Flow 3: Open Settings (Menu -> Settings) and return
        user32.GetClientRect(hwnd, cr)
        click_at(hwnd, cr[2] - 24, 61)
        time.sleep(0.35)
        menu_hwnd = user32.FindWindowW("KitbwBrowserMenuPopup", None)
        assert menu_hwnd != 0, "Browser menu popup did not appear"
        click_at(menu_hwnd, 132, 157)
        time.sleep(1.5)
        click_at(hwnd, 200, 19)
        time.sleep(0.5)
        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/protected?tag=flow3_settings")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.3)

        # Flow 4: Navigate another tab to kitbw://newtab while Tab 1 stays logged in
        user32.SetForegroundWindow(hwnd)
        time.sleep(0.15)
        user32.keybd_event(0x11, 0, 0, 0)
        user32.keybd_event(ord("T"), 0, 0, 0)
        time.sleep(0.05)
        user32.keybd_event(ord("T"), 0, 2, 0)
        user32.keybd_event(0x11, 0, 2, 0)
        time.sleep(0.4)
        navigate_via_address_bar(hwnd, "kitbw://newtab")
        time.sleep(0.4)
        click_at(hwnd, 200, 19)
        time.sleep(0.5)
        nav_count = len([e for e in read_jsonl(log_path) if e.get("event") == "navigation_completed"])
        navigate_via_address_bar(hwnd, f"http://127.0.0.1:{port}/protected?tag=flow4_other_tab_newtab")
        wait_for_event(log_path, "navigation_completed", min_count=nav_count + 1)
        time.sleep(0.3)

        evs = read_jsonl(log_path)
        parked_evs = [e for e in evs if e.get("event") == "controller_closed_and_parked"]
        env_evs = [e for e in evs if e.get("event") == "env_create_requested"]
        required_tags = {"initial", "flow1_blank", "flow2_other_site", "flow3_settings", "flow4_other_tab_newtab"}
        seen_ok_tags = {c["tag"] for c in auth_checks if c["authenticated"]}
        all_ok = (
            required_tags.issubset(seen_ok_tags)
            and all(c["authenticated"] for c in auth_checks)
            and len(env_evs) == 1
        )
        return {
            "passed": all_ok,
            "auth_checks": auth_checks,
            "parked_events_count": len(parked_evs),
            "env_create_count": len(env_evs),
        }
    finally:
        proc.terminate()
        proc.wait(timeout=5)
        srv.shutdown()
        srv2.shutdown()
        srv.server_close()
        srv2.server_close()
        shutil.rmtree(work_dir, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description="KitBrowser session-only HttpOnly login regression")
    parser.add_argument("--exe", default="target/release/kitbw.exe", help="Path to kitbw.exe")
    args = parser.parse_args()
    res = run_login_flows(str(Path(args.exe).resolve()))
    print(json.dumps(res, indent=2))
    if not res["passed"]:
        sys.exit(1)


if __name__ == "__main__":
    main()
