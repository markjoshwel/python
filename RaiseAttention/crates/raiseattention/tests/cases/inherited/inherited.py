"""super() calls what the classes a class inherits from have"""

import json


class Store:
    def save(self, name: str, text: str) -> None:
        with open(name, "w", encoding="utf-8") as file:
            file.write(text)


class Cached(Store):
    def save(self, name: str, text: str) -> None:
        print("saving", name)
        super().save(name, text)


class Lenient(json.JSONDecoder):
    def decode(self, s: str) -> object:
        return super().decode(s.strip())


def main() -> None:
    Cached().save("out.txt", "hello")
    print(Lenient().decode(input()))


if __name__ == "__main__":
    main()
