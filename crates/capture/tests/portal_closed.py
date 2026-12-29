"""Run with /usr/bin/python3. No desktop permission or live bus required."""
from pathlib import Path
import runpy
import unittest
from unittest.mock import Mock

from gi.repository import GLib


class PortalClosed(unittest.TestCase):
    def test_details_quit_main_loop(self):
        portal = runpy.run_path(str(Path(__file__).parents[1] / "src" / "portal.py"))
        loop = GLib.MainLoop()
        bus = Mock()
        portal["watch_closed"](bus, "org.freedesktop.portal.Desktop", "/session", loop)
        callback, signal, interface = bus.add_signal_receiver.call_args.args
        self.assertEqual((signal, interface), ("Closed", "org.freedesktop.portal.Session"))
        expired = []

        def timeout():
            expired.append(True)
            loop.quit()

        guard = GLib.timeout_add(500, timeout)
        GLib.idle_add(callback, {"reason": "revoked"})
        loop.run()
        self.assertFalse(expired)
        GLib.source_remove(guard)


if __name__ == "__main__":
    unittest.main()
