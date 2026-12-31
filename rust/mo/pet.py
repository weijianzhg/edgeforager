"""GTK view for edgeforager mo. All artwork is local, all status comes from stdin."""
import json
import math
import os
import sys
import time
import xml.etree.ElementTree as ET
from functools import lru_cache
from pathlib import Path

try:
    import cairo
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    gi.require_version("Rsvg", "2.0")
    gi.require_version("PangoCairo", "1.0")
    gi.require_foreign("cairo")
    from gi.repository import Gdk, GLib, Gtk, Pango, PangoCairo, Rsvg
except (ImportError, ValueError) as error:
    sys.exit(f"Mo needs GTK 3, PyGObject, Pycairo and librsvg. See docs/mascot.md.\n{error}")

WIDTH, HEIGHT = 184, 158
MENU_TOP = 124
CENTRE = WIDTH // 2
CLOSE = (WIDTH - 16, 16)
COLOURS = {"idle": "#99bfff", "busy": "#69f3d0", "rest": "#ffcf87"}


class Scout:
    """Keep the dashboard cube fixed. Only pose the scout inside its glass lid."""

    def __init__(self, source):
        self.root = ET.parse(source).getroot()
        self.body = self.root.find(".//*[@id='mo-float']")
        self.root.find(".//*[@id='mo-light']").set("display", "none")
        for node in self.body.findall(".//*[@class='lit']"):
            node.set("opacity", "0")
        for name in ("left", "right"):
            eye = self.body.find(f".//*[@id='mo-{name}']")
            ET.SubElement(eye, "{http://www.w3.org/2000/svg}path", {
                "d": "M-46 0 Q0 42 46 0", "stroke": "#422c5f", "stroke-width": "10",
                "stroke-linecap": "round", "fill": "none",
            })
        # Reserve the dashboard's gold spark for validated findings.
        self.lens = ET.fromstring("""<g xmlns="http://www.w3.org/2000/svg">
          <path d="M278 76 L316 5" stroke="#30224e" stroke-width="45" stroke-linecap="round"/>
          <path d="M278 76 L316 5" stroke="#65e3c3" stroke-width="25" stroke-linecap="round"/>
          <circle cx="365" cy="-66" r="85" fill="#a1f4ff" fill-opacity=".42" stroke="#362955" stroke-width="32"/>
          <circle cx="365" cy="-66" r="85" fill="none" stroke="#7affdf" stroke-width="16"/>
          <path d="M315 -76 Q319 -108 352 -115" stroke="white" stroke-width="12" stroke-linecap="round" fill="none"/>
        </g>""")
        self.body.insert(0, self.lens)
        # Older librsvg releases only recognise the namespaced form.
        for node in self.root.iter():
            if "href" in node.attrib:
                node.set("{http://www.w3.org/1999/xlink}href", node.attrib.pop("href"))

    @lru_cache(maxsize=65)
    def frame(self, pose, step):
        angle = step * math.tau / 32
        busy = pose == "busy"
        gaze = .72 + .26 * math.cos(angle) if busy else .48 * math.cos(angle)
        blink = pose == "rest" or step == 22
        for side, name in [(-1, "left"), (1, "right")]:
            eye = self.body.find(f".//*[@id='mo-{name}']")
            x = side * 74 + 46 * gaze
            eye.set("transform", f"translate({x} {33 - side * gaze * 10}) scale(.94 1)")
            for node in eye:
                node.set("display", "inline" if (node is eye[-1]) == blink else "none")
            pupil = eye.find("{*}use")
            pupil.set("transform", f"translate({37 * gaze} {14 * math.sin(angle) - (16 if busy else 0)})")
        mouth = self.body.find(".//*[@id='mo-mouth']")
        mouth.set("transform", f"translate({48 * gaze} 118) scale(.95 .85)")
        arm = self.body.find(".//*[@id='mo-point']")
        tilt = 16 * math.sin(angle) if busy else 56
        arm.set("transform", f"translate(95 110) rotate({tilt}) translate(-95 -110)")
        self.lens.set("opacity", "1" if busy else "0")
        self.lens.set("transform", arm.get("transform"))
        return Rsvg.Handle.new_from_data(ET.tostring(self.root))

    def draw(self, cr, pose, seconds):
        phase = seconds / (3.2 if pose == "busy" else 5)
        viewport = Rsvg.Rectangle()
        viewport.width = viewport.height = 122
        viewport.x = CENTRE - 61
        viewport.y = 0
        self.frame(pose, int(phase * 32) % 32).render_document(cr, viewport)


def colour(cr, value):
    cr.set_source_rgb(*(v / 255 for v in bytes.fromhex(value[1:])))


def pill(cr, x, y, width, height):
    radius = height / 2
    cr.new_sub_path()
    cr.arc(x + width - radius, y + radius, radius, -math.pi / 2, math.pi / 2)
    cr.arc(x + radius, y + radius, radius, math.pi / 2, 1.5 * math.pi)
    cr.close_path()
    colour(cr, "#19192e")
    cr.fill_preserve()
    cr.set_source_rgba(1, 1, 1, .35)
    cr.set_line_width(1)
    cr.stroke()


def caption(cr, text, y, size, dot=None):
    label = PangoCairo.create_layout(cr)
    font = Pango.FontDescription("Sans Bold")
    font.set_absolute_size(size * Pango.SCALE)
    label.set_font_description(font)
    label.set_text(text, -1)
    label.set_width((WIDTH - 28) * Pango.SCALE)
    label.set_ellipsize(Pango.EllipsizeMode.END)
    w, h = label.get_pixel_size()
    width = w + (38 if dot else 22)
    x = CENTRE - width / 2
    pill(cr, x, y - 14, width, 28)
    if dot:
        colour(cr, dot)
        cr.arc(x + 15, y, 4, 0, math.tau)
        cr.fill()
    colour(cr, "#ffffff")
    cr.move_to(round(CENTRE - w / 2) + (7 if dot else 0), round(y - h / 2))
    PangoCairo.show_layout(cr, label)


def paint(cr, scout, status, seconds, menu_open, hover, notice=None):
    pose, title, _ = status
    scout.draw(cr, pose, seconds)
    if not menu_open:
        if notice:
            caption(cr, notice, 137, 12)
        else:
            caption(cr, title, 137, 13, COLOURS[pose])
    if hover or menu_open:
        x, y = CLOSE
        pill(cr, x - 12, y - 12, 24, 24)
        colour(cr, "#ffffff")
        cr.set_line_width(2)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        for d in (-4, 4):
            cr.move_to(x - 4, y - d)
            cr.line_to(x + 4, y + d)
        cr.stroke()


class Pet(Gtk.Window):
    def __init__(self, scout, still):
        super().__init__(title="Mo · EdgeForager")
        self.scout = scout
        self.still = still or not self.get_settings().get_property("gtk-enable-animations")
        self.status = ("idle", "Mo", "Checking activity")
        self.hover = False
        self.press = None
        self.start = time.monotonic()
        self.set_decorated(False)
        self.set_resizable(False)
        self.set_size_request(WIDTH, HEIGHT)
        self.set_keep_above(True)
        self.set_focus_on_map(False)
        self.set_app_paintable(True)
        visual = self.get_screen().get_rgba_visual()
        if visual:
            self.set_visual(visual)
        self.buffer = b""
        self.build_controls()
        self.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK
                        | Gdk.EventMask.BUTTON1_MOTION_MASK | Gdk.EventMask.ENTER_NOTIFY_MASK
                        | Gdk.EventMask.LEAVE_NOTIFY_MASK)
        self.connect("destroy", lambda *_: Gtk.main_quit())
        self.connect("draw", self.draw_pet)
        self.connect("button-press-event", self.pressed)
        self.connect("button-release-event", self.released)
        self.connect("motion-notify-event", self.drag)
        self.connect("enter-notify-event", self.highlight, True)
        self.connect("leave-notify-event", self.highlight, False)
        self.connect("key-press-event", self.key)
        GLib.io_add_watch(sys.stdin, GLib.PRIORITY_DEFAULT, GLib.IO_IN | GLib.IO_HUP, self.update_status)
        self.animation = None

    def build_controls(self):
        self.action = None
        self.pending = False
        self.last_request = None
        self.notice = None
        self.notice_until = 0
        self.controls = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        self.controls.set_margin_top(MENU_TOP)
        self.controls.set_margin_start(5)
        self.controls.set_margin_end(5)
        self.controls.set_margin_bottom(4)
        self.toggle = Gtk.Button(label="Start research")
        self.dashboard = Gtk.Button(label="Open dashboard")
        style = Gtk.CssProvider()
        style.load_from_data(b"""
            button { background: #19192e; color: white; border: 1px solid #68667e;
                     border-radius: 14px; box-shadow: none; text-shadow: none;
                     font: bold 12px Sans; min-height: 30px; padding: 0 4px; }
            button:hover, button:focus { background: #373751; border-color: #99bfff; }
            button.research { background: #79ebcc; color: #102735; border-color: #b2ffeb; }
            button.research:hover, button.research:focus { background: #b2ffeb; }
            button:disabled { background: #393847; border-color: #666578; color: #c5c4d4; }
        """)
        self.toggle.get_style_context().add_class("research")
        for button in (self.toggle, self.dashboard):
            button.get_style_context().add_provider(style, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
            button.connect("clicked", self.request)
            self.controls.pack_start(button, False, False, 0)
        self.add(self.controls)
        self.controls.show_all()
        self.controls.hide()
        self.controls.set_no_show_all(True)
        self.toggle.hide()

    def show_controls(self):
        self.controls.set_visible(not self.controls.get_visible())
        self.queue_draw()

    def request(self, button):
        action = "dashboard" if button is self.dashboard else self.action
        if self.pending or not action:
            return
        # A fast reply can turn Pause into Resume between two clicks.
        now = time.monotonic()
        if self.last_request is not None:
            previous, when = self.last_request
            interval = self.get_settings().get_property("gtk-double-click-time") / 1000
            if previous is button and now - when < interval:
                return
        self.last_request = (button, now)
        self.pending = True
        self.toggle.set_sensitive(False)
        self.dashboard.set_sensitive(False)
        self.notice = None
        print(action, flush=True)

    def clear_notice(self):
        if not self.pending and time.monotonic() >= self.notice_until:
            self.notice = None
            self.queue_draw()
        return False

    def update_status(self, stream, condition):
        # Consume every complete update even when a reply and new state arrive together.
        data = os.read(stream.fileno(), 4096)
        if not data:
            self.destroy()
            return False
        lines = (self.buffer + data).split(b"\n")
        self.buffer = lines.pop()
        for line in lines:
            update = json.loads(line)
            self.status = update["status"]
            self.action = update["action"]
            if update["reply"] is not None:
                self.pending = False
                self.notice = update["reply"]
                if self.notice:
                    # Report failures on the collapsed cube, keeping the menu action-only.
                    self.controls.hide()
                    self.notice_until = time.monotonic() + 4
                    GLib.timeout_add(4100, self.clear_notice)
        labels = {"start": "Start research", "restart": "Start research",
                  "resume": "Resume research", "pause": "Pause research"}
        self.toggle.set_visible(self.action in labels)
        if self.action in labels:
            self.toggle.set_label(labels[self.action])
        self.toggle.set_sensitive(not self.pending and self.action in labels)
        self.dashboard.set_sensitive(not self.pending)
        self.get_accessible().set_name("Mo · " + self.status[2])
        if not self.still and self.status[0] != "rest" and self.animation is None:
            self.animation = GLib.timeout_add(80, self.animate)
        self.queue_draw()
        return True

    def animate(self):
        if self.status[0] == "rest":
            self.animation = None
            return False
        self.queue_draw()
        return True

    def draw_pet(self, _, cr):
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(cairo.OPERATOR_OVER)
        t = 0 if self.still or self.status[0] == "rest" else time.monotonic() - self.start
        paint(cr, self.scout, self.status, t, self.controls.get_visible(), self.hover, self.notice)

    def highlight(self, _, event, hover):
        self.hover = hover
        self.queue_draw()

    def pressed(self, _, event):
        if event.y >= (MENU_TOP if self.controls.get_visible() else HEIGHT):
            return False
        if event.button == 1:
            if math.dist((event.x, event.y), CLOSE) <= 14 and (self.hover or self.controls.get_visible()):
                self.destroy()
            else:
                self.press = (event.x_root, event.y_root)
        return True

    def drag(self, _, event):
        if self.press and math.dist(self.press, (event.x_root, event.y_root)) > 4:
            self.press = None
            self.begin_move_drag(1, int(event.x_root), int(event.y_root), event.time)
        return True

    def released(self, _, event):
        if event.button == 1 and self.press:
            self.press = None
            self.show_controls()
        return True

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            self.destroy()
        elif event.keyval in (Gdk.KEY_space, Gdk.KEY_Return) and not self.get_focus():
            self.show_controls()


if __name__ == "__main__":
    if not Gtk.init_check()[0]:
        sys.exit("Mo needs a graphical desktop. Run edgeforager mo from your desktop session.")
    pet = Pet(Scout(Path(__file__).with_name("mo.svg")), "--still" in sys.argv)
    pet.show_all()
    GLib.idle_add(lambda: print("ready", flush=True))
    Gtk.main()
