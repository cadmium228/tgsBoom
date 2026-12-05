from pathlib import Path

import pytest

from tgsboom.cli import create_parser


def test_parser_defaults():
    args = create_parser().parse_args(["Animals"])

    assert args.pack == "Animals"
    assert args.output is None
    assert args.format is None
    assert args.ffmpeg is None
    assert args.overwrite is False
    assert args.save_token is None
    assert args.clear_saved_token is False
    assert args.verbose is False


def test_parser_accepts_conversion_options():
    args = create_parser().parse_args(
        [
            "https://t.me/addstickers/Animals",
            "--output",
            "results",
            "--format",
            "png",
            "--overwrite",
            "--ffmpeg",
            "tools/ffmpeg.exe",
            "--save-token",
            "--verbose",
        ]
    )

    assert args.output == Path("results")
    assert args.format == "png"
    assert args.ffmpeg == "tools/ffmpeg.exe"
    assert args.overwrite is True
    assert args.save_token is True
    assert args.verbose is True


def test_parser_no_save_token_sets_false():
    args = create_parser().parse_args(["Animals", "--no-save-token"])

    assert args.save_token is False


def test_parser_rejects_mutually_exclusive_token_flags(capsys):
    with pytest.raises(SystemExit) as caught:
        create_parser().parse_args(["Animals", "--save-token", "--no-save-token"])

    assert caught.value.code == 2
    assert "not allowed with argument" in capsys.readouterr().err


def test_parser_rejects_unknown_format(capsys):
    with pytest.raises(SystemExit) as caught:
        create_parser().parse_args(["Animals", "--format", "avi"])

    assert caught.value.code == 2
    assert "invalid choice" in capsys.readouterr().err
