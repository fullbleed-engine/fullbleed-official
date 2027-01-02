# SPDX-License-Identifier: MIT
"""Check exact Unicode extraction from Hindi PDFs with two independent readers.

Install Fullbleed in an empty environment, then install pypdf==7.4.2 and
pypdfium2==5.16.1 for verification. Run python -X utf8 hindi_roundtrip.py
or supply a UTF-8 file with one short phrase per line. A mismatch exits 1.
"""
from html import escape
from importlib.metadata import version
from importlib.resources import files
from io import BytesIO
from pathlib import Path
import sys

from fullbleed import AssetBundle, AssetKind, PdfEngine
from pypdf import PdfReader
import pypdfium2 as pdfium


WORDS = """
कवि किताबें कवियों कविताएँ कविता कविता। कृषि स्थिति कार्यालय निर्णय
प्रदर्शनी कार्यालयों विज्ञान विश्व विद्यालय विश्वविद्यालय विद्यालयों
विद्यार्थी छात्र छात्रा छात्रों कक्षा शिक्षण वार्षिक परीक्षा प्रार्थना
प्रश्न उत्तर संख्या अंश भिन्न गणित गुणा गणना वर्ग क्षेत्रफल दूरी द्रव्यमान
प्रयोग समूह सूची पाठ्यक्रम व्याख्या प्रकाश प्रकाशन प्रकाशक पुस्तक पुस्तकालय
शिक्षक यात्रा शिक्षा हिन्दी हिंदी अंग्रेज़ी हिन्दी। हिन्दीभाषी संस्कृत भाषा
भाषाएँ आपका स्वागत है धन्यवाद नमस्ते नमस्कार नई दिल्ली जयपुर मुंबई मुम्बई
पुणे भारत भारतीय संविधान संस्कृति संस्कार संगीत संगोष्ठी संगठनों देश विदेश
व्यवसाय उद्योग उद्यम प्रशासन प्रबंधक प्रज्ञान व्यक्ति प्रगति प्रग्राम
कार्यक्रम रिपोर्ट वितरण विवरण प्रपत्र मूल्य कुल भुगतान शुल्क व्यापार ग्राहक
आदेश संपर्क उत्पाद मात्रा वस्तु रुपये राशि क्रय विक्रय पृष्ठ अंक पहचान
जानकारी निर्देश उद्योगों प्रशिक्षक प्रशिक्षण प्रशिक्षणार्थी मूल्यांकन
सूचीबद्ध आयोजन सम्मेलन परिचर्चा बातचीत शनिवार दोपहर तारीख़ दिसम्बर अप्रैल
शुक्रवार अगस्त जनवरी फ़रवरी मार्च सितंबर अक्टूबर नवंबर सत्र परिणाम संगठन
गुणवत्ता अधिकतम न्यूनतम मध्य स्वास्थ्य सेवा सार्वजनिक सुरक्षा समुदाय विकास
राष्ट्रीय राष्ट्रीयता उत्कृष्ट उत्कृष्टता प्रस्तुत प्रस्तुति परिशिष्ट
समीक्षा पीडीएफ श्रेणी प्रवेश हस्ताक्षर प्रमाणपत्र कार्यशाला प्रश्नोत्तर
जन्मदिन अक्तूबर विद्यार्थी-मित्र प्रबंधन सफलता तकनीक स्वतंत्र स्वतंत्रता
स्वतंत्रता। लक्ष्य लक्ष्मी स्वच्छता मित्र ज़रूरत विश्वास अर्थ प्रौद्योगिकी
निर्माण प्रसिद्ध प्रतियोगिता बिजली सामने कि की अभी हमेशा द्वितीय तृतीय कृपया
परिसर मॉडल मंच निधि रात्रि निर्देशिका पुष्टि परियोजना दृष्टि दृष्टिकोण
महिलाओं बच्चों बच्चियाँ अध्यक्ष संक्षिप्त कृष्ण दुनिया निष्कर्ष आरक्षण जल्दी
जुड़े हिंदी। लिखना व्यवहार ज्ञान अध्याय त्रिकोण त्रुटि परिवार अधिकार राज्य
राष्ट्र रहस्य कर्म सूर्य धर्म ऊर्जा पृथ्वी शक्ति निश्चय कार्यकर्ता
दिल्ली-स्थित प्रदूषण अर्थव्यवस्था दिल्ली। यात्रा। चिंतन निर्देशित भाषण
केंद्र केन्द्र बैंक ख़र्च कीमत प्रतिशत हस्तलिखित अभिव्यक्ति हुई शिक्षक। हुईं
परीक्षा। सूची। मित्र। शुल्क। हिन्दी, अंग्रेजी सभा सदस्य कृपया।
""".split()

CSS = """@page { size: 460pt 120pt; margin: 0 }
* { margin: 0; padding: 0 }
body { font: 20pt/32pt Example }
p + p { break-before: page }
"""


def check(words):
    """Keep 44 words per PDF so that different spellings can share glyphs."""
    font = files("fullbleed_assets").joinpath("fonts/NotoSans-Regular.ttf")
    bundle = AssetBundle()
    bundle.add_file(str(font), AssetKind.Font, name="Example")
    engine = PdfEngine(document_lang="hi-IN")
    engine.register_bundle(bundle)
    failures = {"pypdf": 0, "PDFium": 0}

    for first in range(0, len(words), 44):
        batch = words[first:first + 44]
        html = "".join(f"<p>{escape(word)}</p>" for word in batch)
        data = bytes(engine.render_pdf(html, CSS))
        pages = PdfReader(BytesIO(data), strict=True).pages
        with pdfium.PdfDocument(data) as document:
            if len(pages) != len(batch) or len(document) != len(batch):
                raise ValueError("Use a short phrase that fits on a single page.")
            for i, word in enumerate(batch):
                page = document[i]
                try:
                    text = page.get_textpage()
                    try:
                        extracted = text.get_text_bounded().strip()
                    finally:
                        text.close()
                finally:
                    page.close()
                readings = {"pypdf": pages[i].extract_text().strip(), "PDFium": extracted}
                for reader, result in readings.items():
                    if result != word:
                        failures[reader] += 1
                        print(f"{reader} line {first + i + 1} expected {word!r}, got {result!r}")

    for reader, count in failures.items():
        print(f"{reader} recovered {len(words) - count}/{len(words)} strings exactly")
    return int(any(failures.values()))


if __name__ == "__main__":
    if len(sys.argv) > 2:
        raise SystemExit("Usage: python -X utf8 hindi_roundtrip.py [phrases.txt]")
    words = WORDS
    if len(sys.argv) == 2:
        words = Path(sys.argv[1]).read_text(encoding="utf-8-sig").splitlines()
    if not words or any(not w or w.strip() != w for w in words):
        raise SystemExit("Supply one non-empty phrase per line without surrounding spaces.")
    for package in ("fullbleed", "pypdf", "pypdfium2"):
        print(package, version(package))
    raise SystemExit(check(words))
