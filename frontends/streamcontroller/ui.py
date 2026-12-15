"""Native widgets for the settings pages.

Every field here is a row that can be *shown* a value without saving it
(`show`), reports a change only when the person made it, and has a Reset that
is enabled only when there is an override to remove. Numbers use spin rows,
colours use the colour chooser, names apply on Enter or on the apply button, and
pictures come from StreamController's own asset manager. No setting is a free
text box that is parsed later.
"""
from gi.repository import Adw, Gdk, Gtk


def section(title, subtitle, rows, expanded=False):
    expander = Adw.ExpanderRow(title=title, subtitle=subtitle)
    expander.set_expanded(expanded)
    for row in rows:
        expander.add_row(row)
    return expander


class Field:
    """A settings row. `show` updates it quietly; `changed` is the person."""

    show = None     # set by each constructor below

    def __init__(self, row, reset=None):
        self.row = row
        self.setting = False
        self.reset = None
        if reset:
            self.reset = Gtk.Button(label="Reset", valign=Gtk.Align.CENTER)
            self.reset.connect("clicked", lambda _: reset())
            row.add_suffix(self.reset)

    def quietly(self, update):
        self.setting = True
        try:
            update()
        finally:
            self.setting = False

    def overridden(self, yes):
        if self.reset:
            self.reset.set_sensitive(bool(yes))

    def enable(self, yes):
        self.row.set_sensitive(bool(yes))


def spin(title, subtitle, low, high, increment, digits, changed, reset=None):
    row = Adw.SpinRow.new_with_range(low, high, increment)
    row.set_title(title)
    row.set_subtitle(subtitle)
    row.set_digits(digits)
    field = Field(row, reset)
    field.show = lambda value, own=True: (
        field.quietly(lambda: row.set_value(value)), field.overridden(own))
    row.connect("notify::value", lambda r, _: None if field.setting else changed(r.get_value()))
    return field


def switch(title, subtitle, changed, reset=None):
    row = Adw.SwitchRow(title=title, subtitle=subtitle)
    field = Field(row, reset)
    field.show = lambda value, own=True: (
        field.quietly(lambda: row.set_active(bool(value))), field.overridden(own))
    row.connect("notify::active", lambda r, _: None if field.setting else changed(r.get_active()))
    return field


def text(title, changed, reset=None):
    """Applies when the apply button is pressed, not on every keystroke."""
    row = Adw.EntryRow(title=title, show_apply_button=True)
    field = Field(row, reset)
    field.show = lambda value, own=True: (
        field.quietly(lambda: row.set_text(value or "")), field.overridden(own))
    row.connect("apply", lambda r: None if field.setting else changed(r.get_text()))
    return field


def colour(title, subtitle, changed, reset=None):
    row = Adw.ActionRow(title=title, subtitle=subtitle)
    button = Gtk.ColorButton(valign=Gtk.Align.CENTER)
    button.set_use_alpha(False)
    field = Field(row, reset)
    row.add_suffix(button)

    def show(value, own=True):
        def update():
            rgba = Gdk.RGBA()
            if rgba.parse(value or "#808080"):
                button.set_rgba(rgba)
        field.quietly(update)
        field.overridden(own)

    def picked(widget):
        if field.setting:
            return
        c = widget.get_rgba()
        changed("#%02x%02x%02x" % tuple(round(v * 255) for v in (c.red, c.green, c.blue)))

    field.show = show
    button.connect("color-set", picked)
    return field


def picture(title, choose, reset):
    """A row whose button opens StreamController's own asset manager."""
    row = Adw.ActionRow(title=title)
    button = Gtk.Button(label="Choose…", valign=Gtk.Align.CENTER)
    button.connect("clicked", lambda _: choose())
    row.add_suffix(button)
    field = Field(row, reset)

    def show(value, own=True, note=""):
        shown = "Automatic" if not value else (
            str(value).rsplit("/", 1)[-1] if str(value).startswith("/") else f"Text: {value}")
        row.set_subtitle(note or shown)
        field.overridden(own and bool(value))
    field.show = show
    return field


def pick_asset(chosen, failed):
    """Ask the host for a picture. It copies the file into its own asset store,
    so the path it returns stays valid when the original moves."""
    try:
        import globals as gl
        gl.app.let_user_select_asset(None, chosen)
    except Exception:
        failed()


def choice(title, subtitle="", enable_search=False):
    row = Adw.ComboRow(title=title, subtitle=subtitle)
    row.set_enable_search(enable_search)
    return row


def model(row, names, selected=0):
    """Show these names with one selected. A row whose names are unchanged is
    not given a new model: replacing a model inside the row's own selection
    handler is not safe, and a person's choice should not flicker."""
    names = list(names)
    current = row.get_model()
    unchanged = current is not None and [
        current.get_string(i) for i in range(current.get_n_items())] == names
    if not unchanged:
        row.set_model(Gtk.StringList.new(names))
    wanted = min(selected, len(names) - 1)
    if names and row.get_selected() != wanted:
        row.set_selected(wanted)


def button(label, clicked, tooltip=""):
    widget = Gtk.Button(label=label, valign=Gtk.Align.CENTER)
    if tooltip:
        widget.set_tooltip_text(tooltip)
    widget.connect("clicked", lambda _: clicked())
    return widget
