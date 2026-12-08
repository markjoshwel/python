"""the old checker's worst habit: a caught exception still reached every caller"""


def leaf(text: str) -> int:
    try:
        return int(text)
    except ValueError:
        return 0


def middle(text: str) -> int:
    return leaf(text) + 1


def top(text: str) -> int:
    return middle(text) * 2


def main() -> None:
    import sys

    print(top(sys.argv[1]))
    print(int(sys.argv[2]))


if __name__ == "__main__":
    main()
