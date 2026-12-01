"""Wait for the other OS runner in this workflow to publish its public artifact."""
import os
import subprocess
import sys
import time

kind = sys.argv[1]
assert kind in {'recipient', 'ticket'}
args = ['gh', 'run', 'download', os.environ['GITHUB_RUN_ID'], '-n',
        f"{kind}-{os.environ['PAIR']}", '-D', 'pair']
for attempt in range(90):
    if subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
        break
    time.sleep(5)
else:
    sys.exit(f'Timed out waiting for the {kind} artifact in this workflow run')
