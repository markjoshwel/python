# mares

**ma**rk's **res**ult class for safe data retrieval

or, as i learnt from opus 4.5, a railway-oriented two-track result pattern for 
explicit success/failure handling

- [the class](#the-class)
- [an example](#an-example)

## the class

```python
@dataclass(frozen=True, slots=True)
class Result(Generic[T]):
    """
    `dataclasses.dataclass` representing a result for safe value retrieval

    attributes:
        `value: T`
            value to return or fallback value if erroneous
        `error: BaseException | None = None`
            exception if any

    methods:
        `def __bool__(self) -> bool: ...`
            method for boolean comparison for exception safety
        `def get(self) -> T: ...`
            method that returns the result value or raises an error
        `def map(self, func: Callable[[T], U], *, default: U) -> Result[U]: ...`
            method that maps the value when not erroneous
        `def bind(self, func: Callable[[T], Result[U]], *, default: U) -> Result[U]: ...`
            method that binds to another Result-returning function
        `def cry(self, *, string: bool = False) -> str | None: ...`
            method that raises or returns an error if the Result is erroneous
        `def wrap(default: R) -> Callable[[Callable[P, R]], Callable[P, Result[R]]]: ...`
            decorator that makes a function return a Result instead of raising

    usage:
        ```python
        # do something
        def wrapped_read(path: str) -> Result[str]:
            try:
                with open(path, encoding="utf-8") as file:
                    contents = file.read()
            except Exception as exc:
                # must pass a default value
                return Result[str]("", error=exc)
            else:
                return Result[str](contents)

        # call function and handle result
        # and check if the result is erroneous
        result = wrapped_read("some_file.txt")

        if not result:
            # .cry() raises the exception
            # (or returns it as a string error message using string=True)
            print(f"error: {result.cry(string=True)}")
            exit()
        else:
            # .get() raises exception or returns value,
            # but since we checked for errors this is safe
            print(result.get())

        # railway-oriented example
        def parse_int(text: str) -> Result[int]:
            try:
                return Result[int](int(text.strip()))
            except ValueError as exc:
                return Result[int](0, error=exc)

        chained = (
            wrapped_read("some_file.txt")
            .bind(parse_int, default=0)
            .map(lambda value: value * 2, default=0)
        )

        if not chained:
            print(f"error: {chained.cry(string=True)}")
        else:
            print(chained.get())
        ```
    """

    value: T
    error: BaseException | None = None

    def __bool__(self) -> bool:
        """
        method for boolean comparison for easier exception handling

        returns: `bool`
            True if `self.error` is None
        """
        return self.error is None

    @overload
    def cry(self, *, string: Literal[False] = False) -> None: ...

    @overload
    def cry(self, *, string: Literal[True]) -> str: ...

    @overload
    def cry(self, *, string: bool) -> str | None: ...

    def cry(self, *, string: bool = False) -> str | None:
        """
        method that raises or returns an error if the Result is erroneous

        arguments:
            `string: bool = False`
                if `self.error` is an Exception, returns it as a string
                error message

        raises: `BaseException`
            if `self.error` is not None and `string` is False

        returns: `str | None`
            returns `self.error` as a string if `string` is True,
            an empty string if `string` is True and `self.error` is None,
            or None if `string` is False
        """

        if isinstance(self.error, BaseException):
            if string:
                message = f"{self.error}"
                name = self.error.__class__.__name__
                return f"{message} ({name})" if (message != "") else name

            raise self.error

        return "" if string else None

    def get(self) -> T:
        """
        method that returns the result value or raises an error

        raises: `BaseException`
            if `self.error` is not None

        returns: `T`
            returns `self.value` if `self.error` is None
        """
        if self.error is not None:
            raise self.error
        return self.value

    def map(self, func: Callable[[T], U], *, default: U) -> "Result[U]":
        """
        method that maps the value when not erroneous

        arguments:
            `func: Callable[[T], U]`
                function to transform the value
            `default: U`
                fallback value if this Result is erroneous

        returns: `Result[U]`
            returns a new Result with the transformed value,
            or `default` with the same error
        """
        if self.error is not None:
            return Result(default, error=self.error)
        return Result(func(self.value))

    def bind(self, func: Callable[[T], "Result[U]"], *, default: U) -> "Result[U]":
        """
        method that binds to another Result-returning function

        arguments:
            `func: Callable[[T], Result[U]]`
                function to transform the value into a Result
            `default: U`
                fallback value if this Result is erroneous

        returns: `Result[U]`
            returns the bound Result, or `default` with the same error
        """
        if self.error is not None:
            return Result(default, error=self.error)
        return func(self.value)

    @staticmethod
    def wrap(default: R) -> Callable[[Callable[P, R]], Callable[P, "Result[R]"]]:
        """
        decorator that makes a function return a Result instead of raising

        arguments:
            `default: R`
                value the Result holds when the function raises

        returns: `Callable[[Callable[P, R]], Callable[P, Result[R]]]`
            the decorator

        usage:
            ```python
            @Result.wrap(default=0)
            def parse(text: str) -> int:
                return int(text)
            ```
        """

        def result_decorator(func: Callable[P, R]) -> Callable[P, Result[R]]:
            @wraps(func)
            def wrapper(*args: P.args, **kwargs: P.kwargs) -> Result[R]:
                try:
                    return Result(func(*args, **kwargs))
                except Exception as exc:
                    return Result(default, error=exc)

            return wrapper

        return result_decorator
```

## an example

```python
import json

from mares import Result


@Result.wrap(default=dict[str, object]())
def read_json(path: str) -> dict[str, object]:
    with open(path, encoding="utf-8") as file:
        settings: dict[str, object] = json.load(file)
    return settings


@Result.wrap(default=None)
def write_text(path: str, text: str) -> None:
    with open(path, "w", encoding="utf-8") as file:
        _ = file.write(text)


def get_port(settings: dict[str, object]) -> Result[int]:
    port = settings.get("port")
    if isinstance(port, int) and 0 < port < 65536:
        return Result(port)
    return Result(8080, error=ValueError(f"bad port: {port!r}"))


address = (
    read_json("settings.json")
    .bind(get_port, default=8080)
    .map(lambda port: f"127.0.0.1:{port}", default="127.0.0.1:8080")
)

if not address:
    # the settings file is optional: warn and use the fallback
    print(f"warning: {address.cry(string=True)}")

# recording the address is not: if it fails, let it raise
write_text("last-address.txt", address.value).cry()
print(f"serving on {address.value}")
```

**bonus!** this is available as a library, and as a quick insertion tool.

```
pip install mares

uv add mares

uvx mares insert path/to/file.py   # in place of a line that's just "# mares"
```
