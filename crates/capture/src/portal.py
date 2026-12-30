"""Optional Linux helper. D-Bus and PipeWire stay on one portal session."""
import os
import struct
import sys
import time
import dbus
import gi
from dbus.mainloop.glib import DBusGMainLoop

gi.require_version("Gst", "1.0")
from gi.repository import GLib, Gst

def watch_closed(bus, dest, session, loop):
    def closed(details):
        loop.quit()

    return bus.add_signal_receiver(closed, "Closed", "org.freedesktop.portal.Session",
                                   bus_name=dest, path=session)


def release_inputs(rd, session, held, buttons):
    for items, notify in ((held, rd.NotifyKeyboardKeycode), (buttons, rd.NotifyPointerButton)):
        for item in list(items):
            try:
                notify(session, {}, item, 0)
            except dbus.DBusException:
                pass  # Session may already be revoked.
            items.discard(item)


def main():
    size = (1, 1)
    DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    dest = "org.freedesktop.portal.Desktop"
    root = "/org/freedesktop/portal/desktop"
    proxy = bus.get_object(dest, root)
    rd = dbus.Interface(proxy, "org.freedesktop.portal.RemoteDesktop")
    sc = dbus.Interface(proxy, "org.freedesktop.portal.ScreenCast")
    loop = GLib.MainLoop()


    def request(method, *args, **options):
        token = "r" + str(time.monotonic_ns())
        sender = bus.get_unique_name()[1:].replace(".", "_")
        result = []

        def response(code, props):
            result.extend((code, props))
            loop.quit()

        sub = bus.add_signal_receiver(
            response, "Response", "org.freedesktop.portal.Request",
            bus_name=dest, path=f"{root}/request/{sender}/{token}")
        method(*args, dict(options, handle_token=token))
        deadline = GLib.timeout_add_seconds(60, loop.quit)
        loop.run()
        sub.remove()
        if not result or result[0]:
            raise RuntimeError("Portal request denied or expired")
        GLib.source_remove(deadline)
        return result[1]


    session = dbus.ObjectPath(request(rd.CreateSession, session_handle_token=f"neardesk_{os.getpid()}_{time.monotonic_ns()}")["session_handle"])
    request(rd.SelectDevices, session, types=dbus.UInt32(3))
    request(sc.SelectSources, session, types=dbus.UInt32(1), multiple=False, cursor_mode=dbus.UInt32(2))
    selection = request(rd.Start, session, "")
    node, props = selection["streams"][0]
    devices = selection.get("devices", 0)
    fd = sc.OpenPipeWireRemote(session, {}).take()
    Gst.init(None)
    pipeline = Gst.parse_launch(
        f"pipewiresrc fd={fd} path={int(node)} do-timestamp=true ! "
        "videoconvert ! video/x-raw,format=BGRA ! appsink name=sink sync=false max-buffers=1 drop=true")
    sink = pipeline.get_by_name("sink")
    held = set()
    buttons = set()


    def release():
        release_inputs(rd, session, held, buttons)


    def control(stream, condition):
        nonlocal pending
        chunk = os.read(stream.fileno(), 4096)
        if not chunk:
            loop.quit()
            return False
        pending += chunk
        while b"\n" in pending:
            line, pending = pending.split(b"\n", 1)
            inject(line.decode("ascii"))
        return True


    pending = b""


    def inject(line):
        cmd, *args = line.split()
        if cmd == "release":
            release()
        elif cmd == "key" and devices & 1:
            key, down = map(int, args)
            rd.NotifyKeyboardKeycode(session, {}, key, down)
            (held.add if down else held.discard)(key)
        elif devices & 2:
            if cmd == "move":
                w, h = props.get("size", size)
                rd.NotifyPointerMotionAbsolute(session, {}, node, float(args[0])*(w-1), float(args[1])*(h-1))
            elif cmd == "button":
                button, down = map(int, args)
                rd.NotifyPointerButton(session, {}, button, down)
                (buttons.add if down else buttons.discard)(button)
            elif cmd == "wheel":
                for axis, steps in enumerate((-float(args[1]), float(args[0]))):
                    if steps:
                        rd.NotifyPointerAxisDiscrete(session, {}, axis, int(steps))


    def sample(sink):
        nonlocal size
        packet = sink.emit("pull-sample")
        caps = packet.get_caps().get_structure(0)
        size = caps.get_value("width"), caps.get_value("height")
        buf = packet.get_buffer()
        length = buf.get_size()
        stride, tail = divmod(length, size[1])
        if tail or stride < size[0]*4:
            return Gst.FlowReturn.ERROR
        try:
            sys.stdout.buffer.write(struct.pack("<III", *size, stride))
            sys.stdout.buffer.write(buf.extract_dup(0, length))
            sys.stdout.buffer.flush()
        except BrokenPipeError:
            loop.quit()
            return Gst.FlowReturn.ERROR
        return Gst.FlowReturn.OK


    sink.set_property("emit-signals", True)
    sink.connect("new-sample", sample)
    events = pipeline.get_bus()
    events.add_signal_watch()
    events.connect("message::error", lambda *_: loop.quit())
    events.connect("message::eos", lambda *_: loop.quit())
    watch_closed(bus, dest, session, loop)
    GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, control)
    pipeline.set_state(Gst.State.PLAYING)
    try:
        loop.run()
    finally:
        pipeline.set_state(Gst.State.NULL)
        release()


if __name__ == "__main__":
    main()
