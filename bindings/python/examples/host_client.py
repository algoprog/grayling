"""The engine host of this computer: the one engine that every program using Grayling shares (it is started when it is not running).

    python host_client.py          # needs the `grayling` program (GRAYLING_BIN, or on the PATH)
"""

import time

from grayling import Client

with Client.connect() as c:
    print("host", c.host, "state:", c.state()["status"]["state"])
    for _ in range(200):  # the first request starts the load and is answered "starting"
        a = c.suggest(text="Please let me know if you have any ques", precision=0.3)
        if a is not None:
            break
        time.sleep(0.05)
    print(a)
