"""GTK view for edgeforager mo. All artwork is local, all status comes from stdin."""
import json
import math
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
CENTRE = WIDTH // 2
CLOSE = (WIDTH - 16, 16)
COLOURS = {"idle": "#99bfff", "busy": "#69f3d0", "rest": "#ffcf87"}


class Scout:
    """Lift the dashboard's scout out of the cube. Cache the short pose cycle."""

    def __init__(self, source):
        svg = ET.parse(source).getroot()
        self.root = ET.Element(svg.tag, viewBox="-335 -355 870 730")
        self.root.append(svg.find("{*}defs"))
        self.body = svg.find(".//*[@id='mo-float']")
        self.body.set("transform", "translate(0 0)")
        self.body.set("stroke", "none")
        self.root.append(self.body)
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
        bob = math.sin(phase * math.tau)
        viewport = Rsvg.Rectangle()
        viewport.width, viewport.height = 137, 115
        viewport.x = CENTRE - 68 + (15 if pose != "busy" else 0)
        viewport.y = 3 + 5 * bob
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


def paint(cr, scout, status, seconds, detail, hover, demo):
    pose, title, message = status
    scout.draw(cr, pose, seconds)
    if detail:
        caption(cr, message, 137, 12)
    else:
        caption(cr, title, 137, 13, COLOURS[pose])
    if demo:
        cr.save()
        cr.translate(34 - CENTRE, 0)
        caption(cr, "DEMO", 16, 10)
        cr.restore()
    if hover or detail:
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
    def __init__(self, scout, still, roam, demo):
        super().__init__(title="Mo · EdgeForager")
        self.scout = scout
        self.still = still or not self.get_settings().get_property("gtk-enable-animations")
        self.demo = demo
        self.status = ("idle", "Mo", "Checking activity")
        self.hover = self.detail = False
        self.press = None
        self.start = time.monotonic()
        self.set_decorated(False)
        self.set_resizable(False)
        self.set_default_size(WIDTH, HEIGHT)
        self.set_keep_above(True)
        self.set_focus_on_map(False)
        self.set_app_paintable(True)
        visual = self.get_screen().get_rgba_visual()
        if visual:
            self.set_visual(visual)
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
        if not self.still:
            GLib.timeout_add(80, self.animate)
            if roam and "Wayland" not in type(self.get_display()).__name__:
                self.direction = -1
                GLib.timeout_add(100, self.drift)

    def update_status(self, stream, condition):
        line = stream.readline()
        if not line:
            self.destroy()
            return False
        self.status = json.loads(line)
        self.get_accessible().set_name("Mo · " + self.status[2])
        self.queue_draw()
        return True

    def animate(self):
        if self.status[0] != "rest":
            self.queue_draw()
        return True

    def drift(self):
        if self.get_mapped() and self.status[0] == "busy" and not (self.hover or self.detail or self.press):
            area = self.get_display().get_monitor_at_window(self.get_window()).get_workarea()
            x, y = self.get_position()
            if x <= area.x or x + WIDTH >= area.x + area.width:
                self.direction = 1 if x <= area.x else -1
            self.move(max(area.x, min(x + 2 * self.direction, area.x + area.width - WIDTH)), y)
        return True

    def draw_pet(self, _, cr):
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(cairo.OPERATOR_OVER)
        t = 0 if self.still or self.status[0] == "rest" else time.monotonic() - self.start
        paint(cr, self.scout, self.status, t, self.detail, self.hover, self.demo)

    def highlight(self, _, event, hover):
        self.hover = hover
        self.queue_draw()

    def pressed(self, _, event):
        if event.button == 1:
            if math.dist((event.x, event.y), CLOSE) <= 14 and (self.hover or self.detail):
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
            self.detail = not self.detail
            self.queue_draw()
        return True

    def key(self, _, event):
        if event.keyval == Gdk.KEY_Escape:
            self.destroy()
        elif event.keyval in (Gdk.KEY_space, Gdk.KEY_Return):
            self.detail = not self.detail
            self.queue_draw()


if __name__ == "__main__":
    if not Gtk.init_check()[0]:
        sys.exit("Mo needs a graphical desktop. Run edgeforager mo from your desktop session.")
    pet = Pet(Scout(Path(__file__).with_name("mo.svg")), "--still" in sys.argv,
              "--roam" in sys.argv, "--demo" in sys.argv)
    pet.show_all()
    Gtk.main()
