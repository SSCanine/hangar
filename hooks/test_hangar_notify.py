"""What the hook plays and shows for a chat. Run it from the repo folder: python -m pytest hooks"""
import importlib
import io
import json
import os
import sys
import time
import wave

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import hangar_notify  # noqa: E402

with open(os.path.join(HERE, "..", "tests", "notices-cases.json"), encoding="utf-8") as fh:
    CASES = json.load(fh)["cases"]
NOON = time.mktime((2030, 1, 5, 12, 0, 0, 0, 0, -1))


@pytest.fixture
def hook(tmp_path, monkeypatch):
    monkeypatch.setenv("APPDATA", str(tmp_path))
    mod = importlib.reload(hangar_notify)
    data = tmp_path / "app.hangar.desktop"
    data.mkdir()
    (data / "chat-colors.json").write_text(json.dumps({"s-blue": "blue", "0a1b2c3d": "red"}), encoding="utf-8")
    monkeypatch.setattr(mod, "JOBS", str(tmp_path / "jobs"))
    return mod


def test_a_color_has_its_default_sound(hook):
    assert hook.decide("done", "s-blue", {}, NOON) == ("vibraphone", 100, True)
    assert hook.decide("done", "0a1b2c3d-0000", {}, NOON)[0] == "steel-drum"  # colored under its job id
    assert hook.decide("done", "s-none", {}, NOON)[0] == "usual"


def test_picked_sounds(hook):
    def sound(chat, colors):
        return hook.decide("done", chat, {"colors": colors}, NOON)[0]

    assert sound("s-blue", {"blue": "owl"}) == "owl"
    assert sound("s-blue", {"blue": "none"}) == ""
    assert sound("s-blue", {}) == "usual"
    assert sound("s-blue", {"blue": "../x"}) == "usual"
    assert sound("s-none", {"plain": "coin"}) == "coin"


@pytest.mark.parametrize("case", CASES, ids=[c["name"] for c in CASES])
def test_the_same_cases_as_hangar(hook, case):
    h, m = case.get("clock", "12:00").split(":")
    now = time.mktime((2030, 1, 5, int(h), int(m), 0, 0, 0, -1))
    prefs = {"kinds": {case["kind"]: case.get("set", {})}, "colors": case.get("colors", {}), "quiet": dict(case.get("quiet", {}))}
    if "rest" in case:
        prefs["quiet"]["until"] = now * 1000 + case["rest"]
    sound, volume, popup = hook.decide(case["kind"], "s-blue" if "color" in case else "s-none", prefs, now)
    assert (sound, popup) == (case["sound"], case["popup"])
    if sound:
        assert volume == case["volume"]


def test_settings_from_before_the_page(hook):
    old = {"chime": True, "chime_waiting": False, "style": "glass", "toast": False, "colors": {}}
    assert hook.decide("done", "s", old, NOON) == ("usual", 100, False)
    assert hook.decide("waiting", "s", old, NOON)[0] == ""
    assert hook.decide("waiting", "s", {"chime": False}, NOON)[0] == ""
    assert os.path.basename(hook.sound_file("usual", "done", "glass")) == "glass-done.wav"


DAMAGED = ["", "{", "[]", "7", "null", '{"kinds": 3, "quiet": [], "colors": "x", "style": 4}', '{"kinds": {"done": {"sound": {}, "volume": "x", "muted": "no", "popup": 0}}, "quiet": {"on": true, "from": "x", "to": null}}']


@pytest.fixture
def run(hook, tmp_path, monkeypatch):
    """Runs the whole hook for one event and returns what it played and how many it showed."""
    import winsound

    played, shown = [], []
    monkeypatch.setattr(winsound, "PlaySound", lambda sound, flags: played.append((sound, flags)))
    monkeypatch.setattr(hook, "toast", lambda item: shown.append(item))

    def go(settings, event="Stop", session="s-blue"):
        played.clear()
        shown.clear()
        if settings is not None:
            (tmp_path / "app.hangar.desktop" / "notify.json").write_text(settings, encoding="utf-8")
        body = {"hook_event_name": event, "session_id": session, "cwd": "D:\\Projects\\notes", "last_assistant_message": "Done.", "message": "Claude needs your permission"}
        monkeypatch.setattr(sys, "stdin", io.StringIO(json.dumps(body)))
        hook.main()
        return list(played), len(shown)

    return go


@pytest.mark.parametrize("settings", [None, *DAMAGED])
def test_missing_or_damaged_settings_still_give_one_sound(run, settings):
    played, shown = run(settings)
    assert (len(played), shown) == (1, 1)


@pytest.mark.parametrize("event", ["Stop", "Notification"])
@pytest.mark.parametrize("session", ["s-blue", "s-none"])
def test_one_event_never_gives_two_sounds(run, event, session):
    for sound in (None, "owl", "none"):
        for muted in (False, True):
            for volume in (0, 30, 100):
                for colors in ({}, {"blue": "harp", "plain": "coin"}, {"blue": "none"}):
                    kind = {"sound": sound, "volume": volume, "muted": muted, "popup": True}
                    played, shown = run(json.dumps({"kinds": {"done": kind, "waiting": kind}, "colors": colors}), event, session)
                    assert len(played) <= 1
                    assert shown == 1
                    if muted or volume == 0:
                        assert not played


def test_quiet_still_lists_the_message(run, hook):
    played, shown = run(json.dumps({"quiet": {"until": (time.time() + 1800) * 1000}}))
    assert (played, shown) == ([], 0)
    with open(hook.INBOX, encoding="utf-8") as fh:
        assert json.loads(fh.readlines()[-1])["text"] == "Done."


def test_half_the_volume_is_half_as_loud(hook):
    path = hook.sound_file("harp", "done", "bell")

    def peak(source):
        import array

        with wave.open(source, "rb") as w:
            return w.getnframes(), max(map(abs, array.array("h", w.readframes(w.getnframes()))))

    (frames, loud), (same, soft) = peak(path), peak(io.BytesIO(hook.quieter(path, 50)))
    assert same == frames
    assert abs(soft - loud / 2) <= 1
