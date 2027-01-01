"""Tests of site/build.py: python -m unittest discover -s site (from toa/)."""
from __future__ import annotations

import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build  # noqa: E402


def stub_spec_page(lang_code: str) -> str:
    """Fill site/src/spec-page.html the way scripts/spec/build.py does before site/build.py runs."""
    template = (build.SRC / build.SPEC_PAGE).read_bytes().decode("utf-8")
    values = {
        "lang": "zh-CN" if lang_code == "zh" else "en",
        "title": "TOA 0.3",
        "version": "0.3",
        "revision": "revision 1 · 2026-12-01 · abcdef0",
        "other_lang": "en" if lang_code == "zh" else "zh",
        "downloads": "",
        "toc": '<li><a href="#s1">1 Overview</a></li>',
        "chapters": '<li><a href="#s1">1 Overview</a></li>',
        "body": '<h2 id="s1">1 Overview</h2><p>Normative text.</p>',
    }
    for key, value in values.items():
        template = template.replace("{{" + key + "}}", value)
    return template


class PlainAnalogBadges(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls._tmp = tempfile.TemporaryDirectory()
        cls.out = Path(cls._tmp.name) / "dist"
        for code in ("en", "zh"):
            spec_path = cls.out / code / "spec" / "0.3" / "index.html"
            spec_path.parent.mkdir(parents=True, exist_ok=True)
            spec_path.write_bytes(stub_spec_page(code).encode("utf-8"))
        cls.report = build.Site(incubating=True).build(cls.out)

    @classmethod
    def tearDownClass(cls):
        cls._tmp.cleanup()

    def test_check_mode_passes(self):
        report = build.Site(incubating=True).build(self.out, check=True)
        self.assertTrue(any(line.startswith("en/index.html:") for line in report))
        self.assertTrue(any(line.startswith("zh/spec-page.html:") for line in report))

    def test_all_six_pages_and_locales(self):
        pages = [*build.PAGES, "spec/0.3/index.html"]
        for code in ("en", "zh"):
            is_zh = code == "zh"
            expected_href = "https://plain-analog.github.io/zh/" if is_zh else "https://plain-analog.github.io/"
            pill_light = "included-zh-light.svg" if is_zh else "included-light.svg"
            pill_dark = "included-zh-dark.svg" if is_zh else "included-dark.svg"
            pill_dims = 'width="146" height="24"' if is_zh else 'width="170" height="24"'
            pill_alt = 'alt="PlainAnalog 收录"' if is_zh else 'alt="PlainAnalog Included"'
            card_light = "card-included-zh-light.svg" if is_zh else "card-included-light.svg"
            card_dark = "card-included-zh-dark.svg" if is_zh else "card-included-dark.svg"
            card_dims = 'width="227" height="40"' if is_zh else 'width="236" height="40"'
            card_alt = 'alt="PlainAnalog 已收录"' if is_zh else 'alt="Included in PlainAnalog Design Flow"'
            expected_dt = "生态" if is_zh else "Ecosystem"

            for rel in pages:
                with self.subTest(lang=code, page=rel):
                    html_text = (self.out / code / rel).read_bytes().decode("utf-8")
                    for marker in (
                        build.PLAIN_ANALOG_PILL,
                        build.PLAIN_ANALOG_FOOT,
                        build.PLAIN_ANALOG_HERO,
                        build.PLAIN_ANALOG_DT,
                    ):
                        self.assertNotIn(marker, html_text)

                    top_m = re.search(r'<header class="top">.*?</header>', html_text, re.S)
                    self.assertIsNotNone(top_m)
                    top_html = top_m.group(0)
                    self.assertIn(f'<a class="eco-badge eco-badge-pill" href="{expected_href}" rel="noopener">', top_html)
                    self.assertIn(
                        f'<img class="eco-badge-light" src="https://plain-analog.github.io/badges/v1/{pill_light}" '
                        f'{pill_dims} decoding="async" {pill_alt}>',
                        top_html,
                    )
                    self.assertIn(
                        f'<img class="eco-badge-dark" src="https://plain-analog.github.io/badges/v1/{pill_dark}" '
                        f'{pill_dims} decoding="async" {pill_alt}>',
                        top_html,
                    )
                    self.assertNotIn('loading="lazy"', top_html)

                    foot_m = re.search(r"<footer>.*?</footer>", html_text, re.S)
                    self.assertIsNotNone(foot_m)
                    foot_html = foot_m.group(0)
                    self.assertIn(f'<div class="foot-eco"><a class="eco-badge" href="{expected_href}" rel="noopener">', foot_html)
                    self.assertIn(
                        f'<img class="eco-badge-light" src="https://plain-analog.github.io/badges/v1/{card_light}" '
                        f'{card_dims} loading="lazy" decoding="async" {card_alt}>',
                        foot_html,
                    )
                    self.assertIn(
                        f'<img class="eco-badge-dark" src="https://plain-analog.github.io/badges/v1/{card_dark}" '
                        f'{card_dims} loading="lazy" decoding="async" {card_alt}>',
                        foot_html,
                    )

                    if rel == "index.html":
                        plate_m = re.search(r'<div class="plate-eco">.*?</div>', html_text, re.S)
                        self.assertIsNotNone(plate_m)
                        plate_html = plate_m.group(0)
                        self.assertIn(f"<dt>{expected_dt}</dt>", plate_html)
                        self.assertIn(f'<a class="eco-badge" href="{expected_href}" rel="noopener">', plate_html)
                        self.assertIn(
                            f'<img class="eco-badge-light" src="https://plain-analog.github.io/badges/v1/{card_light}" '
                            f'{card_dims} decoding="async" {card_alt}>',
                            plate_html,
                        )
                        self.assertIn(
                            f'<img class="eco-badge-dark" src="https://plain-analog.github.io/badges/v1/{card_dark}" '
                            f'{card_dims} decoding="async" {card_alt}>',
                            plate_html,
                        )
                        self.assertNotIn('loading="lazy"', plate_html)
                    else:
                        self.assertNotIn("plate-eco", html_text)

                    if not is_zh:
                        self.assertNotIn("included-zh", top_html)
                        self.assertNotIn("card-included-zh", foot_html)
                        top_no_lang = re.sub(r'<div class="lang-list">.*?</div>', "", top_html, flags=re.S)
                        self.assertIsNone(build.CJK_RE.search(top_no_lang))
                        self.assertIsNone(build.CJK_RE.search(foot_html))
                        if rel == "index.html":
                            self.assertIsNone(build.CJK_RE.search(plate_html))

    def test_other_locales_default_to_english_without_cjk(self):
        for code in ("ja", "de", "fr"):
            pill = build.plainanalog_pill(code)
            card = build.plainanalog_card(code, lazy=False)
            dt = build.plainanalog_dt(code)
            self.assertEqual(dt, "Ecosystem")
            self.assertIn('href="https://plain-analog.github.io/"', pill)
            self.assertIn("included-light.svg", pill)
            self.assertIn("card-included-dark.svg", card)
            for snippet in (pill, card, dt):
                self.assertIsNone(build.CJK_RE.search(snippet))

    def test_no_analytics_keeps_footer_badge_on_its_own_block(self):
        site = build.Site(incubating=True, analytics=False)
        en = next(l for l in site.languages if l["code"] == "en")
        src = (build.SRC / "index.html").read_bytes().decode("utf-8")
        html_text, _, _ = site.render("index.html", src, en)
        foot_m = re.search(r"<footer>.*?</footer>", html_text, re.S)
        self.assertIsNotNone(foot_m)
        self.assertNotIn("foot-note", foot_m.group(0))
        self.assertIn('<div class="foot-eco"><a class="eco-badge"', foot_m.group(0))

    def test_check_reports_missing_plainanalog_markers(self):
        site = build.Site(incubating=True)
        orig_src = build.SRC
        with tempfile.TemporaryDirectory() as tmp:
            tmp_src = Path(tmp) / "src"
            tmp_src.mkdir()
            for f in orig_src.iterdir():
                if f.is_file():
                    (tmp_src / f.name).write_bytes(f.read_bytes())
            idx = tmp_src / "index.html"
            idx.write_bytes(idx.read_bytes().replace(build.PLAIN_ANALOG_HERO.encode(), b""))
            spec = tmp_src / build.SPEC_PAGE
            spec.write_bytes(spec.read_bytes().replace(build.PLAIN_ANALOG_PILL.encode(), b""))
            build.SRC = tmp_src
            try:
                with self.assertRaises(build.BuildError) as ctx:
                    site.build(Path(tmp) / "dist", check=True)
            finally:
                build.SRC = orig_src
            msg = str(ctx.exception)
            self.assertIn(build.PLAIN_ANALOG_HERO, msg)
            self.assertIn(build.PLAIN_ANALOG_PILL, msg)

    def test_css_theme_and_fallback_rules(self):
        css = (build.SRC / "assets" / "site.css").read_bytes().decode("utf-8")
        self.assertIn(':root[data-theme="dark"] .eco-badge .eco-badge-light{display:none}', css)
        self.assertIn(':root[data-theme="dark"] .eco-badge .eco-badge-dark{display:block}', css)
        self.assertIn(':root:not([data-theme="light"]) .eco-badge .eco-badge-light{display:none}', css)
        self.assertIn(':root:not([data-theme="light"]) .eco-badge .eco-badge-dark{display:block}', css)
        self.assertRegex(css, r"@media\s*\(max-width:\s*\d+px\)\s*\{\s*\.top\s+\.eco-badge-pill\s*\{\s*display:\s*none")
        eco_block = css[css.index("/* PlainAnalog ecosystem inclusion badges */"):]
        self.assertNotRegex(eco_block, r"line-height\s*:\s*0\b")


if __name__ == "__main__":
    unittest.main()
