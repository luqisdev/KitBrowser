import argparse
import ctypes
import http.server
import json
import shutil
import socketserver
import subprocess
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

FIXTURE_PATH = Path(__file__).resolve().parent / "fixtures" / "simple.html"


def find_main_hwnd(pid: int) -> int:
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

    deadline = time.time() + 10.0
    while time.time() < deadline:
        hwnd_found.clear()
        user32.EnumWindows(EnumWindowsProc(cb), 0)
        if hwnd_found:
            return hwnd_found[0]
        time.sleep(0.1)
    return 0


def measure_breakdown(root_pid: int):
    ps_cmd = (
        f"$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,CommandLine;"
        f"$tree = @({root_pid}); $added = $true;"
        f"while ($added) {{ $added = $false; foreach ($p in $all) {{ if ($tree -contains $p.ParentProcessId -and -not ($tree -contains $p.ProcessId)) {{ $tree += $p.ProcessId; $added = $true }} }} }};"
        f"$procs = Get-Process -Id $tree -ErrorAction SilentlyContinue;"
        f"$pwsMap = @{{}}; foreach ($pr in $procs) {{ $pwsMap[[int]$pr.Id] = $pr.PrivateMemorySize64 }};"
        f"$hostM = 0; $browserM = 0; $gpuM = 0; $rendM = 0; $otherWv2M = 0; $rendCnt = 0; $wv2Cnt = 0;"
        f"foreach ($p in $all) {{ $pidInt = [int]$p.ProcessId; if (-not ($tree -contains $pidInt)) {{ continue }}; $m = [double]($pwsMap[$pidInt]); if ($pidInt -eq {root_pid}) {{ $hostM += $m; continue }}; if ($p.Name -like '*webview2*') {{ $wv2Cnt++; $cmd = [string]$p.CommandLine; if ($cmd -match '--type=renderer') {{ $rendM += $m; $rendCnt++ }} elseif ($cmd -match '--type=gpu-process') {{ $gpuM += $m }} elseif ($cmd -match '--type=') {{ $otherWv2M += $m }} else {{ $browserM += $m }} }} }};"
        f"$tot = $hostM + $browserM + $gpuM + $rendM + $otherWv2M;"
        f"[PSCustomObject]@{{host=[math]::Round($hostM/1MB,2); browser=[math]::Round($browserM/1MB,2); gpu=[math]::Round($gpuM/1MB,2); renderer=[math]::Round($rendM/1MB,2); renderer_cnt=$rendCnt; other_wv2=[math]::Round($otherWv2M/1MB,2); wv2_cnt=$wv2Cnt; total=[math]::Round($tot/1MB,2)}} | ConvertTo-Json"
    )
    out = subprocess.check_output(["powershell", "-NoProfile", "-Command", ps_cmd], text=True)
    return json.loads(out)


def run_benchmark(exe_path: str, runs: int = 5):
    fixture_bytes = (
        FIXTURE_PATH.read_bytes()
        if FIXTURE_PATH.is_file()
        else b"<!doctype html><html><title>Simple</title><body><p>Simple page</p></body></html>"
    )

    class SimpleHandler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(fixture_bytes)))
            self.end_headers()
            self.wfile.write(fixture_bytes)

    srv = socketserver.TCPServer(("127.0.0.1", 0), SimpleHandler)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()

    rows = []
    try:
        for r in range(1, runs + 1):
            prof = tempfile.mkdtemp(prefix=f"kitbrowser_bd_{r}_")
            proc = subprocess.Popen([exe_path, "--profile-dir", prof])
            try:
                hwnd = find_main_hwnd(proc.pid)
                if hwnd == 0:
                    raise RuntimeError("Main browser window did not appear")
                addr = user32.GetDlgItem(hwnd, 1001)
                user32.SendMessageW(addr, 0x000C, 0, ctypes.c_wchar_p(f"http://127.0.0.1:{port}/"))
                user32.PostMessageW(addr, WM_KEYDOWN, VK_RETURN, 0)
                user32.PostMessageW(addr, WM_KEYUP, VK_RETURN, 0)
                time.sleep(2.2)
                loaded = measure_breakdown(proc.pid)

                # Switch to a blank tab ('+' button) and wait 4.0s to settle
                lp = (19 << 16) | 240
                user32.PostMessageW(hwnd, WM_LBUTTONDOWN, 1, lp)
                user32.PostMessageW(hwnd, WM_LBUTTONUP, 0, lp)
                time.sleep(4.0)
                settled_parked = measure_breakdown(proc.pid)

                # Return to Tab 1 and close it to verify WebView2 teardown
                lp_t1 = (19 << 16) | 100
                user32.PostMessageW(hwnd, WM_LBUTTONDOWN, 1, lp_t1)
                user32.PostMessageW(hwnd, WM_LBUTTONUP, 0, lp_t1)
                time.sleep(0.3)
                lp_close = (19 << 16) | 204
                user32.PostMessageW(hwnd, WM_LBUTTONDOWN, 1, lp_close)
                user32.PostMessageW(hwnd, WM_LBUTTONUP, 0, lp_close)
                time.sleep(2.0)
                after_close_final = measure_breakdown(proc.pid)

                rows.append(
                    {
                        "run": r,
                        "loaded": loaded,
                        "settled_parked": settled_parked,
                        "after_close_final": after_close_final,
                    }
                )
            finally:
                proc.terminate()
                proc.wait(timeout=5)
                shutil.rmtree(prof, ignore_errors=True)
    finally:
        srv.shutdown()
        srv.server_close()

    def med(stage, key):
        vals = sorted(row[stage][key] for row in rows)
        return vals[len(vals) // 2]

    keys = ("host", "browser", "gpu", "renderer", "renderer_cnt", "other_wv2", "wv2_cnt", "total")
    return {
        "runs": runs,
        "fixture": "benchmarks/public/fixtures/simple.html",
        "metric": "Private Working Set (MiB), host + attributable WebView2 processes",
        "loaded_median": {k: med("loaded", k) for k in keys},
        "settled_parked_median": {k: med("settled_parked", k) for k in keys},
        "after_close_final_median": {k: med("after_close_final", k) for k in keys},
        "rows": rows,
    }


def main():
    parser = argparse.ArgumentParser(description="KitBrowser simple-page process memory breakdown")
    parser.add_argument("--exe", default="target/release/kitbw.exe", help="Path to kitbw.exe")
    parser.add_argument("--runs", type=int, default=5, help="Number of matched runs")
    args = parser.parse_args()

    exe_path = str(Path(args.exe).resolve())
    summary = run_benchmark(exe_path, args.runs)
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
