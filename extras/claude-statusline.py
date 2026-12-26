"""Claude Code status line that saves limit readings for acidrain, then runs your own status line.

In ~/.claude/settings.json, put your current command after this script:

  "statusLine": {"type": "command", "command": "python C:/path/to/claude-statusline.py your-old-command its-args"}

It saves only `rate_limits` and a timestamp, to ~/.acidrain/claude-limits.json. If saving fails, your
status line still works. Claude Code sends limits on subscription plans, after the first reply of a session.
"""
import json, os, subprocess, sys, time
from pathlib import Path

raw = sys.stdin.buffer.read()
try:
    limits = json.loads(raw).get("rate_limits")
    if limits:
        out = Path.home() / ".acidrain" / "claude-limits.json"
        out.parent.mkdir(exist_ok=True)
        tmp = out.with_suffix(f".{os.getpid()}.tmp")
        tmp.write_text(json.dumps({"at": int(time.time()), "rate_limits": limits}))
        os.replace(tmp, out)
except Exception:
    pass
if sys.argv[1:]:
    sys.exit(subprocess.run(sys.argv[1:], input=raw).returncode)
