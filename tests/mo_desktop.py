"""Run with system Python and GTK 3. Use xvfb-run -a on headless Linux."""
import io
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "rust/mo"))
from pet import CLOSE, HEIGHT, MENU_TOP, WIDTH, GLib, Gtk, Pet, Scout, cairo, paint

SCOUT = Scout(ROOT / "src/assets/mo.svg")


class Desktop(unittest.TestCase):
    def test_transparent_poses_and_menu(self):
        def render(pose, t=0, menu_open=False):
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, WIDTH, HEIGHT)
            paint(cairo.Context(surface), SCOUT, (pose, "Researching", "Analysing evidence"),
                  t, menu_open, False)
            pixels = bytes(surface.get_data())
            self.assertEqual(pixels[:4], bytes(4))
            self.assertTrue(any(pixels[:100 * surface.get_stride()]))
            return pixels

        busy = render("busy")
        self.assertNotEqual(render("idle"), busy)
        self.assertNotEqual(render("rest"), render("idle"))
        self.assertNotEqual(render("busy", .8), busy)
        # The status pill disappears completely when buttons take its place.
        self.assertTrue(any(busy[MENU_TOP * WIDTH * 4:]))
        self.assertFalse(any(render("busy", menu_open=True)[MENU_TOP * WIDTH * 4:]))

    def test_glass_cube_stays_in_place(self):
        # The opaque glass cube has a fixed outline, even as Mo changes pose.
        def silhouette(pose, t):
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, WIDTH, HEIGHT)
            SCOUT.draw(cairo.Context(surface), pose, t)
            alpha = 3 if sys.byteorder == "little" else 0
            return bytes(surface.get_data())[alpha::4]

        outline = silhouette("idle", 0)
        self.assertGreater(outline.count(255), 7000)
        for pose, duration in [("idle", 5), ("busy", 3.2), ("rest", 0)]:
            for step in range(32 if duration else 1):
                self.assertEqual(silhouette(pose, duration * step / 32), outline)

    @unittest.skipUnless(Gtk.init_check()[0], "use xvfb-run or a desktop session")
    def test_window(self):
        # Keep the pipe open as the embedded launcher does.
        import os
        reader, writer = os.pipe()
        with os.fdopen(reader) as stream, os.fdopen(writer, "w") as out, patch("sys.stdin", stream):
            pet = Pet(SCOUT, still=True)
            pet.show_all()
            out.write('{"status":["busy","Reviewing","Checking the analysis"],"action":"pause","reply":null}\n')
            out.flush()
            context = GLib.MainContext.default()
            while context.pending():
                context.iteration(False)
            self.assertEqual(pet.status[1], "Reviewing")
            self.assertEqual(tuple(pet.get_size()), (WIDTH, HEIGHT))
            event = SimpleNamespace(button=1, x=80, y=70, x_root=80, y_root=70, time=1)
            pet.pressed(pet, event)
            pet.released(pet, event)
            self.assertTrue(pet.controls.get_visible())
            self.assertEqual(pet.controls.get_margin_top(), MENU_TOP)
            self.assertEqual(pet.dashboard.get_label(), "Open dashboard")
            self.assertEqual(pet.toggle.get_label(), "Pause research")
            with patch("sys.stdout", new_callable=io.StringIO) as requests, \
                    patch("pet.time.monotonic", return_value=10) as clock:
                pet.toggle.clicked()
                pet.toggle.clicked()
                self.assertEqual(requests.getvalue(), "pause\n")
                self.assertFalse(pet.toggle.get_sensitive())
                out.write('{"status":["rest","Paused","Research on hold"],"action":"resume","reply":""}\n')
                out.flush()
                while context.pending():
                    context.iteration(False)
                self.assertEqual(pet.toggle.get_label(), "Resume research")
                self.assertTrue(pet.toggle.get_sensitive())
                # A second click after the reply must not undo the first one.
                pet.toggle.clicked()
                self.assertEqual(requests.getvalue(), "pause\n")
                clock.return_value += pet.get_settings().get_property("gtk-double-click-time") / 1000 + .1
                pet.toggle.clicked()
                self.assertEqual(requests.getvalue(), "pause\nresume\n")
                out.write('{"status":["idle","Monitoring","Between scans"],"action":"pause","reply":""}\n')
                out.flush()
                while context.pending():
                    context.iteration(False)
                pet.dashboard.clicked()
                self.assertEqual(requests.getvalue(), "pause\nresume\ndashboard\n")
            with patch.object(pet, "begin_move_drag") as move:
                pet.pressed(pet, event)
                event.x_root += 20
                pet.drag(pet, event)
                pet.released(pet, event)
                move.assert_called_once()
                self.assertTrue(pet.controls.get_visible())
            out.write('{"status":["idle","Setup needed","Run setup"],"action":null,"reply":"Dashboard unavailable"}\n')
            out.flush()
            while context.pending():
                context.iteration(False)
            self.assertFalse(pet.controls.get_visible())
            pet.show_controls()
            self.assertEqual([b.get_label() for b in pet.controls if b.get_visible()], ["Open dashboard"])
            out.write('{"status":["idle","Idle","No active research"],"action":"start","reply":null}\n')
            out.flush()
            while context.pending():
                context.iteration(False)
            self.assertEqual([b.get_label() for b in pet.controls if b.get_visible()],
                             ["Start research", "Open dashboard"])
            event.x, event.y = CLOSE
            GLib.idle_add(lambda: pet.pressed(pet, event) and False)
            GLib.timeout_add_seconds(3, Gtk.main_quit)
            Gtk.main()
            self.assertFalse(pet.get_visible())


if __name__ == "__main__":
    unittest.main()
