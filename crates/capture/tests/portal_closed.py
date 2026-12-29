"""Run with /usr/bin/python3. No desktop permission or live bus required."""
from pathlib import Path
import runpy
import unittest
from unittest.mock import Mock

from gi.repository import GLib


class PortalClosed(unittest.TestCase):
    def test_release_after_revocation(self):
        import dbus
        portal = runpy.run_path(str(Path(__file__).parents[1] / "src" / "portal.py"))
        rd = Mock()
        rd.NotifyKeyboardKeycode.side_effect = dbus.DBusException()
        rd.NotifyPointerButton.side_effect = dbus.DBusException()
        keys, buttons = {1, 2}, {3, 4}
        portal["release_inputs"](rd, "/session", keys, buttons)
        self.assertFalse(keys or buttons)
        self.assertEqual(rd.NotifyKeyboardKeycode.call_count, 2)
        self.assertEqual(rd.NotifyPointerButton.call_count, 2)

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
