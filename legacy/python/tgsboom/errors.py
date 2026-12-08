class TgsBoomError(Exception):
    """Base class for errors that can be shown without a traceback."""


class ValidationError(TgsBoomError):
    pass


class ConfigError(TgsBoomError):
    pass


class DependencyError(TgsBoomError):
    pass


class TelegramError(TgsBoomError):
    pass


class ConversionError(TgsBoomError):
    pass


class CancelledError(TgsBoomError):
    pass
