import pytest

from tgsboom.errors import ValidationError
from tgsboom.utils import extract_set_name, sanitize_filename


@pytest.mark.parametrize(
    ("value", "expected"),
    [
        ("  Animals_1  ", "Animals_1"),
        ("https://t.me/addstickers/Animals_1", "Animals_1"),
        ("https://www.t.me/addstickers/Animals%5F1?ignored=yes", "Animals_1"),
        ("https://telegram.me/addstickers/Pack123", "Pack123"),
        ("tg://addstickers?set=Pack_2", "Pack_2"),
    ],
)
def test_extract_set_name_accepts_names_and_telegram_urls(value, expected):
    assert extract_set_name(value) == expected


@pytest.mark.parametrize(
    "value",
    [
        "",
        "   ",
        "bad-name",
        "a" * 65,
        "http://t.me/addstickers/Animals",
        "https://example.com/addstickers/Animals",
        "https://t.me/stickers/Animals",
        "https://t.me/addstickers/",
        "https://t.me/addstickers/One/Two",
        "tg://wrong?set=Animals",
        "tg://addstickers?set=bad-name",
    ],
)
def test_extract_set_name_rejects_invalid_input(value):
    with pytest.raises(ValidationError):
        extract_set_name(value)


@pytest.mark.parametrize(
    ("name", "expected"),
    [
        ("normal.txt", "normal.txt"),
        ("a<b>c.txt", "a_b_c.txt"),
        ("  many   spaces  ", "many spaces"),
        ("trailing. ", "trailing"),
        ("...", "sticker"),
        ("CON", "_CON"),
        ("lpt1.txt", "_lpt1.txt"),
        ("com9.backup.txt", "_com9.backup.txt"),
    ],
)
def test_sanitize_filename(name, expected):
    assert sanitize_filename(name) == expected


def test_sanitize_filename_replaces_all_windows_forbidden_characters():
    cleaned = sanitize_filename('a<>:"/\\|?*\x00b')

    assert cleaned.startswith("a")
    assert cleaned.endswith("b")
    assert not set(cleaned) & set('<>:"/\\|?*')
    assert "\x00" not in cleaned


def test_sanitize_filename_uses_custom_fallback():
    assert sanitize_filename(" . ", fallback="frame") == "frame"


def test_sanitize_filename_truncates_without_losing_suffix():
    assert sanitize_filename("abcdef.txt", max_length=8) == "abcd.txt"
