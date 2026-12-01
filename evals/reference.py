"""Known-good solutions for the 30 eval fixtures.

Used only by `run_eval.py --selftest` to prove the acceptance checks are not
broken: every check must pass on its reference solution and fail on the buggy
original. If this test fails, the eval's numbers are meaningless.

These are not model output and are never scored.
"""

REFERENCE = {
    "B01": "def discount(price, percent):\n    return price * (1 - percent / 100)\n",
    "B02": "def average(values):\n    return sum(values) / len(values) if values else 0.0\n",
    "B03": "def slugify(text):\n    return '-'.join(text.lower().split())\n",
    "B04": (
        "import re\n\n"
        "def parse_duration(text):\n"
        "    total = 0\n"
        "    for value, unit in re.findall(r'(\\d+)([hms])', text):\n"
        "        total += int(value) * {'h': 3600, 'm': 60, 's': 1}[unit]\n"
        "    return total\n"
    ),
    "B05": "def retry_delay(base, attempt):\n    return base * (2 ** attempt)\n",
    "B06": (
        "def is_palindrome(text):\n"
        "    clean = ''.join(c.lower() for c in text if c.isalnum())\n"
        "    return clean == clean[::-1]\n"
    ),
    "B07": (
        "def chunk(values, size):\n"
        "    return [values[i:i + size] for i in range(0, len(values), size)]\n"
    ),
    "B08": (
        "def median(values):\n"
        "    ordered = sorted(values)\n"
        "    mid = len(ordered) // 2\n"
        "    if len(ordered) % 2:\n"
        "        return ordered[mid]\n"
        "    return (ordered[mid - 1] + ordered[mid]) / 2\n"
    ),
    "B09": "def fahrenheit(celsius):\n    return celsius * 1.8 + 32\n",
    "B10": (
        "import string\n\n"
        "def word_count(text):\n"
        "    return sum(1 for w in text.split() if w.strip(string.punctuation).isalpha())\n"
    ),
    "F01": (
        "def flatten(values):\n"
        "    out = []\n"
        "    for v in values:\n"
        "        if isinstance(v, list):\n"
        "            out.extend(flatten(v))\n"
        "        else:\n"
        "            out.append(v)\n"
        "    return out\n"
    ),
    "F02": (
        "def dedupe(values):\n"
        "    seen = set()\n"
        "    out = []\n"
        "    for v in values:\n"
        "        if v not in seen:\n"
        "            seen.add(v)\n"
        "            out.append(v)\n"
        "    return out\n"
    ),
    "F03": (
        "import csv\nimport io\n\n"
        "def parse_csv_line(line):\n"
        "    return next(csv.reader(io.StringIO(line)))\n"
    ),
    "F04": (
        "def fib(n):\n"
        "    a, b = 0, 1\n"
        "    for _ in range(n):\n"
        "        a, b = b, a + b\n"
        "    return a\n"
    ),
    "F05": (
        "def to_roman(n):\n"
        "    table = [(1000, 'M'), (900, 'CM'), (500, 'D'), (400, 'CD'), (100, 'C'),\n"
        "             (90, 'XC'), (50, 'L'), (40, 'XL'), (10, 'X'), (9, 'IX'),\n"
        "             (5, 'V'), (4, 'IV'), (1, 'I')]\n"
        "    out = ''\n"
        "    for value, glyph in table:\n"
        "        while n >= value:\n"
        "            out += glyph\n"
        "            n -= value\n"
        "    return out\n"
    ),
    "F06": (
        "def group_by(items, key):\n"
        "    out = {}\n"
        "    for item in items:\n"
        "        out.setdefault(key(item), []).append(item)\n"
        "    return out\n"
    ),
    "F07": (
        "def safe_div(a, b, default=None):\n"
        "    if b == 0:\n"
        "        return default\n"
        "    return a / b\n"
    ),
    "F08": (
        "def truncate(text, limit, suffix='...'):\n"
        "    if len(text) <= limit:\n"
        "        return text\n"
        "    return text[:max(0, limit - len(suffix))] + suffix\n"
    ),
    "F09": (
        "from itertools import groupby\n\n"
        "def run_length(text):\n"
        "    return ''.join(c + str(len(list(g))) for c, g in groupby(text))\n"
    ),
    "F10": (
        "def valid_email(text):\n"
        "    if text.count('@') != 1 or any(c.isspace() for c in text):\n"
        "        return False\n"
        "    local, domain = text.split('@')\n"
        "    return bool(local) and '.' in domain and not domain.startswith('.') and not domain.endswith('.')\n"
    ),
    "R01": (
        "def add(a, b):\n    return a + b\n\n"
        "def sub(a, b):\n    return a - b\n\n"
        "def mul(a, b):\n    return a * b\n"
    ),
    "R02": "def hello():\n    return 'hi'\n\ndef hello_to(name):\n    return 'hi ' + name\n",
    "R03": (
        "def page_count(total, size):\n    return (total + size - 1) // size\n\n"
        "def paginate(items, size):\n"
        "    return [items[i:i + size] for i in range(0, len(items), size)]\n"
    ),
    "R04": (
        "def clamp(x, low, high):\n    return max(low, min(high, x))\n\n"
        "def lerp(a, b, t):\n    return a + (b - a) * t\n\n"
        "def clamp01(x):\n    return clamp(x, 0, 1)\n"
    ),
    "R05": "def is_odd(n):\n    return n % 2 == 1\n\ndef is_even(n):\n    return n % 2 == 0\n",
    "R06": "def reverse(text):\n    return text[::-1]\n\ndef reverse_words(text):\n    return ' '.join(reversed(text.split(' ')))\n",
    "R07": "def sum_list(values):\n    return sum(values)\n\ndef sum_squares(values):\n    return sum(v * v for v in values)\n",
    "R08": "def upper(text):\n    return text.upper()\n\ndef title_case(text):\n    return text.title()\n",
    "R09": (
        "def startswith(text, prefix):\n    return text.startswith(prefix)\n\n"
        "def strip_prefix(text, prefix):\n"
        "    return text[len(prefix):] if text.startswith(prefix) else text\n"
    ),
    "R10": (
        "def count_consonants(text):\n"
        "    return sum(1 for c in text.lower() if c in 'bcdfghjklmnpqrstvwxyz')\n\n"
        "def count_vowels(text):\n"
        "    return sum(1 for c in text.lower() if c in 'aeiou')\n"
    ),
}

# Reference solutions for the two-file suite. Both files are given in full, so a
# check that passes here has a real, working target -- and a check that passes on
# the buggy original is caught by `--selftest`.
REFERENCE_MULTI = {
    "M01": {
        "util.py": "def normalize(text):\n    return text.strip().lower()\n",
        "app.py": "def slug(text):\n    return '-'.join(text.split())\n",
    },
    "M02": {
        "helpers.py": "def clamp(value, low, high):\n    if value < low:\n        return low\n"
                      "    if value > high:\n        return high\n    return value\n",
        "app.py": "from helpers import clamp\n\n\ndef parse_port(text):\n    port = int(text)\n"
                  "    return clamp(port, 1, 65535)\n",
    },
    "M03": {
        "dates.py": "def fmt(year, month, day):\n    return f\"{year}-{month:02d}-{day:02d}\"\n",
        "app.py": "from dates import fmt\n\n\ndef stamp(year, month, day):\n"
                  "    return fmt(year, month + 1, day)\n",
    },
    "M04": {
        "money.py": "def cents(value):\n    return round(value, 2)\n",
        "app.py": "from money import cents\n\n\ndef total(prices):\n"
                  "    return sum(cents(p) for p in prices)\n",
    },
}
