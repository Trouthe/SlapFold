# Serves the update from this machine, slowly enough to watch it arrive.
import http.server, sys, time


class Slow(http.server.SimpleHTTPRequestHandler):
    def copyfile(self, source, out):
        data = source.read()
        step = max(1, len(data) // 25)
        for i in range(0, len(data), step):
            out.write(data[i : i + step])
            if len(data) > 100_000:
                time.sleep(0.12)


http.server.ThreadingHTTPServer(("127.0.0.1", 8765), lambda *a: Slow(*a, directory=sys.argv[1])).serve_forever()
