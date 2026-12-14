"""Tests for stt_server.snap (vocabulary spelling + the user's fixes). Run: python -m pytest stt"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
_argv, sys.argv = sys.argv, [sys.argv[0]]
from stt_server import snap  # noqa: E402

sys.argv = _argv

V = ["ComfyUI", "Notepad Plus", "Hangar", "example.com", "Sky Garden", "LoRA", "VRAM", "AI"]


def test_split_merged_and_case():
    assert snap("is the comfy UI queue idle?", V, []) == "is the ComfyUI queue idle?"
    assert snap("a project called NotepadPlus with port 8080.", V, []) == "a project called Notepad Plus with port 8080."
    assert snap("hang ar, check it", V, []) == "Hangar, check it"
    assert snap("start the LoRa training", V, []) == "start the LoRA training"


def test_dot_names_and_sentence_end():
    assert snap("Reply to the example dot com chat.", V, []) == "Reply to the example.com chat."
    assert snap("push it to sky garden.", V, []) == "push it to Sky Garden."
    assert snap("open the hangar.", V, []) == "open the Hangar."


def test_never_joins_across_punctuation_or_short_names():
    assert snap("Sky, garden", V, []) == "Sky, garden"
    assert snap("the ai said hi", V, []) == "the ai said hi"  # "AI" is under 4 letters


def test_fixes_whole_words_only():
    fixes = [["cash", "cache"], ["sky guard in", "Sky Garden"]]
    assert snap("clear the cash folder", [], fixes) == "clear the cache folder"
    assert snap("cashews are big", [], fixes) == "cashews are big"
    assert snap("In Sky Guard In, the scan is slow", [], fixes) == "In Sky Garden, the scan is slow"


def test_empty():
    assert snap("", V, []) == ""
    assert snap("nothing to do", [], []) == "nothing to do"
