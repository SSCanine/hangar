"""The sound of a finished recording: python -m pytest stt/test_audio.py (no mic, no model)."""

import io
import sys
import wave
from pathlib import Path

import numpy as np
import pytest
from fastapi import HTTPException

sys.path.insert(0, str(Path(__file__).parent))
import stt_server as s  # noqa: E402


def record(take, listening=False):
    s.live.reset(48000, "")
    s.live.take = take
    s.live.raw = [np.full(48000, 0.5, np.float32)]
    s.live.listening = listening


def test_the_recording_comes_back_as_a_wav():
    record("1700000000001")
    with wave.open(io.BytesIO(s.listen_audio("1700000000001").body)) as w:
        assert (w.getnchannels(), w.getframerate(), w.getnframes()) == (1, 16000, 16000)
        assert abs(np.frombuffer(w.readframes(10), "<i2")[5] - 16383) < 3


@pytest.mark.parametrize("take, asked, listening", [("b", "a", False), ("a", "a", True), ("", "", False)])
def test_only_the_named_and_finished_one(take, asked, listening):
    record(take, listening)
    with pytest.raises(HTTPException) as e:
        s.listen_audio(asked)
    assert e.value.status_code == 404


def test_health_says_it_can():
    assert s.health()["live"]["audio"] is True
