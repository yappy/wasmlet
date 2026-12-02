#!/usr/bin/python3

import json
import re
import sys
from html.parser import HTMLParser


class ParamParser(HTMLParser):
    def __init__(self):
        super().__init__()
        self.params = {}

    def handle_starttag(self, tag, attrs):
        if tag != "param":
            return

        attributes = dict(attrs)
        name = attributes.get("name")
        value = attributes.get("value")
        if name is not None and value is not None:
            self.params[name] = value


def toml_string(value):
    # JSON string escapes also work in TOML, which additionally requires DEL to be escaped.
    return json.dumps(value, ensure_ascii=False).replace("\x7f", "\\u007f")


def main():
    parser = ParamParser()
    parser.feed(sys.stdin.buffer.read().decode("utf-8"))
    parser.close()

    for name, value in parser.params.items():
        key = name if re.fullmatch(r"[A-Za-z0-9_-]+", name) else toml_string(name)
        sys.stdout.buffer.write(f"{key} = {toml_string(value)}\n".encode("utf-8"))


if __name__ == "__main__":
    main()

