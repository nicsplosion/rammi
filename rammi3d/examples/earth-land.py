# Makes earth-land.txt from Natural Earth's 1:110m land polygons (public domain,
# https://www.naturalearthdata.com): python3 earth-land.py ne_110m_land.geojson 256 128 > earth-land.txt
# Rasterises Natural Earth land polygons into an equirectangular text mask:
# '.' ocean, '#' land, '*' ice (Antarctica, Greenland).
import json, sys
src, W, H = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
d = json.load(open(src))
rings = []
for f in d["features"]:
    g = f["geometry"]
    polys = [g["coordinates"]] if g["type"] == "Polygon" else g["coordinates"]
    for p in polys:
        for ring in p:
            xs = [c[0] for c in ring]; ys = [c[1] for c in ring]
            rings.append((min(xs), max(xs), min(ys), max(ys), ring))
def inside(lon, lat):
    hit = False
    for x0, x1, y0, y1, ring in rings:
        if lon < x0 or lon > x1 or lat < y0 or lat > y1:
            continue
        n = len(ring)
        j = n - 1
        for i in range(n):
            xi, yi = ring[i]; xj, yj = ring[j]
            if (yi > lat) != (yj > lat) and lon < (xj - xi) * (lat - yi) / (yj - yi) + xi:
                hit = not hit
            j = i
    return hit
out = []
for r in range(H):
    lat = 90 - (r + 0.5) * 180 / H
    row = []
    for c in range(W):
        lon = -180 + (c + 0.5) * 360 / W
        if lat < -60 and (inside(lon, lat) or lat < -78):
            row.append("*")
        elif inside(lon, lat):
            greenland = lat > 59.5 and -74 < lon < -11 and not (lat < 66 and lon < -50)
            row.append("*" if greenland else "#")
        else:
            row.append(".")
    out.append("".join(row))
print("\n".join(out))
