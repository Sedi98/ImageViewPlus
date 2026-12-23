"""Downloads the public sample files into test-files/ (not committed)."""
import os, sys, urllib.request, urllib.parse
from concurrent.futures import ThreadPoolExecutor
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'test-files')
for sub in ('hdr-png', 'photo', 'exr', 'apng', 'other', 'jxl'):
    os.makedirs(os.path.join(root, sub), exist_ok=True)
G = 'https://raw.githubusercontent.com/digitaltvguy/CICP-Test-Files-PNG3rdEd-TIFF-MOV-MXF-AVIF-also-mDCV-and-cLLI/main/PNG/'
def g(p): return G + urllib.parse.quote(p)
W = 'PNG - with 3rd Edition cICP mDCV cLLI Chunks/'
O = 'PNG - with cICP 3rd Edition Chunk ONLY/'
items = [('hdr-png/' + p.rsplit('/', 1)[1], g(p)) for p in [
    W + 'PNG-HLG-FancyColorBars-16bit-cICP-mDCV-max1000nits-min.0005nits-FR.png',
    W + 'PNG-PQ-BT.2111-ColorBars-16bit-cICP-mDCV-max1Knit-min.0005nit-cLLI-FR.png',
    W + 'PNG-PQ-BT.2111-ColorBars-16bit-cICP-mDCV-max4Knit-min.0005nit-cLLI-FR.png',
    O + 'PNG cICP Only Full Range/PNG-HLG-FancyColorBars-16bit-cICP-FR.png',
    O + 'PNG cICP Only Full Range/PNG-SDR-BT.709-ColorBars-Tent-Valley-Grayscale-16bit-cICP-FR.png',
    O + 'PNG cICP Only Narrow Range/PNG-HLG-FancyColorBars-16bit-cICP-NR.png']]
P = 'https://dl.polyhaven.org/file/ph-assets/HDRIs/'
n = 'kloofendal_48d_partly_cloudy_puresky'
items += [(f'photo/{n}_2k.hdr', f'{P}hdr/2k/{n}_2k.hdr'), (f'photo/{n}_2k.exr', f'{P}exr/2k/{n}_2k.exr'),
          (f'photo/{n}_16k.hdr', f'{P}hdr/16k%2B/{n}_16k.hdr'), (f'photo/{n}_16k.exr', f'{P}exr/16k%2B/{n}_16k.exr')]
E = 'https://raw.githubusercontent.com/AcademySoftwareFoundation/openexr-images/main/'
items += [('exr/' + p.replace('/', '_'), E + p) for p in [
    'ScanLines/Desk.exr', 'ScanLines/StillLife.exr', 'Tiles/GoldenGate.exr', 'Chromaticities/XYZ.exr', 'Chromaticities/Rec709.exr',
    'TestImages/BrightRingsNanInf.exr', 'TestImages/AllHalfValues.exr']]
items += [(f'apng/{i:03}.png', f'https://philip.html5.org/tests/apng/{i:03}.png') for i in range(39)]
items += [('other/animated.webp', 'https://www.gstatic.com/webp/animated/1.webp'),
          ('other/animated.gif', 'https://upload.wikimedia.org/wikipedia/commons/2/2c/Rotating_earth_%28large%29.gif'),
          ('other/display-p3.png', 'https://webkit.org/blog-files/color-gamut/Webkit-logo-P3.png'),
          ('other/transparent.png', 'http://www.schaik.com/pngsuite/basn6a08.png')]
items += [(f'other/{n}.png', f'http://www.schaik.com/pngsuite/{n}.png') for n in ('g10n0g16', 'g10n2c08', 'ccwn2c08')]
# JPEG XL
J = 'https://raw.githubusercontent.com/libjxl/conformance/master/testcases/'
items += [(f'jxl/{n}.jxl', f'{J}{n}/input.jxl') for n in (
    'alpha_nonpremultiplied', 'alpha_premultiplied', 'bench_oriented_brg', 'bike', 'cafe', 'cmyk_layers',
    'grayscale', 'animation_newtons_cradle', 'sunset_logo', 'lossless_pfm', 'progressive', 'patches_lossless')]
items += [('jxl/pq_gradient.jxl', 'https://raw.githubusercontent.com/libjxl/testdata/main/jxl/pq_gradient.jxl')]
def get(item):
    name, url = item
    try:
        req = urllib.request.Request(url, headers={'User-Agent': 'test-file-fetch/1.0'})
        if os.path.exists(os.path.join(root, name)): return None
        data = urllib.request.urlopen(req, timeout=300).read()
        folder = name.split('/')[0]
        if folder == 'jxl': ok = data[:2] == b'\xff\x0a' or data[4:8] == b'JXL '
        else: ok = data[:4] in (b'\x89PNG', b'RIFF', b'GIF8', b'\x76\x2f\x31\x01') or data[:2] == b'#?'
        if not ok: return f'BAD {name}: unexpected content'
        open(os.path.join(root, name), 'wb').write(data)
        return None
    except Exception as e:
        return f'FAIL {name}: {e}'
with ThreadPoolExecutor(8) as ex:
    bad = [r for r in ex.map(get, items) if r]
print(len(items) - len(bad), 'ok of', len(items))
print('\n'.join(bad))
