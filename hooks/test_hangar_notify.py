"""Which sound the hook plays for a chat. Run it from the repo folder: python -m pytest hooks"""
import importlib
import json
import os
import sys

import pytest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hangar_notify  # noqa: E402


@pytest.fixture
def hook(tmp_path, monkeypatch):
    monkeypatch.setenv("APPDATA", str(tmp_path))
    mod = importlib.reload(hangar_notify)
    data = tmp_path / "app.hangar.desktop"
    data.mkdir()
    (data / "chat-colors.json").write_text(json.dumps({"s-blue": "blue", "0a1b2c3d": "red"}), encoding="utf-8")
    return mod


def name(sound):
    return sound and os.path.basename(sound)


def test_a_color_has_its_default_sound(hook):
    assert name(hook.chat_sound("s-blue", {})) == "chat-vibraphone.wav"
    assert name(hook.chat_sound("0a1b2c3d-0000", {})) == "chat-steel-drum.wav"  # colored under its job id
    assert hook.chat_sound("s-none", {}) is None  # no color: the usual chime


def test_picked_sounds(hook):
    assert name(hook.chat_sound("s-blue", {"colors": {"blue": "owl"}})) == "chat-owl.wav"
    assert hook.chat_sound("s-blue", {"colors": {"blue": "none"}}) == ""
    assert hook.chat_sound("s-blue", {"colors": {}}) is None
    assert hook.chat_sound("s-blue", {"colors": {"blue": "../x"}}) is None
    assert name(hook.chat_sound("s-none", {"colors": {"plain": "coin"}})) == "chat-coin.wav"
