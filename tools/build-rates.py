"""Regenerate rates/ from the Census and NLR downloads. Requires pyshp and shapely."""
import csv
import json
import struct
import sys
from pathlib import Path
from collections import defaultdict
import shapefile
from shapely.geometry import shape

source = Path(sys.argv[1])
out = Path(__file__).resolve().parents[1] / "rates"
out.mkdir(exist_ok=True)
providers = {}
zones = defaultdict(set)
for name in ["iou_zipcodes_2025.csv", "non_iou_zipcodes_2025.csv"]:
    with (source / name).open(encoding="utf-8-sig", newline="") as file:
        for row in csv.DictReader(file):
            if row["service_type"] != "Bundled" or not row["res_rate"]:
                continue
            rate = float(row["res_rate"])
            if not 0 < rate < 10:
                continue
            key = row["eiaid"] + "-" + row["state"]
            providers[key] = (row["utility_name"], round(rate, 7))
            zones[row["zip"].zfill(5)].add(key)

(out / "utilities.json").write_text(json.dumps(
    [providers, {k: sorted(v) for k,v in zones.items()}],
    sort_keys=True, separators=(",", ":")), encoding="utf-8")

# Compact bounding boxes followed by rings of points quantized relative to each box.
# Test all rings with even/odd fill to preserve holes and disconnected areas.
with shapefile.Reader(str(source / "areas.zip")) as db, (out / "zcta.bin").open("wb") as f:
    for rec in db.iterShapeRecords():
        geom = shape(rec.shape.__geo_interface__).simplify(0.00075, preserve_topology=True)
        parts = geom.geoms if geom.geom_type == "MultiPolygon" else [geom]
        for part in parts:
            if part.is_empty:
                continue
            left, bottom, right, top = part.bounds
            points = bytearray()
            for ring in [part.exterior, *part.interiors]:
                points.extend(struct.pack("<I", len(ring.coords)))
                for x,y in ring.coords:
                    points.extend(struct.pack("<HH",round((x-left)*65535/(right-left)),
                                              round((y-bottom)*65535/(top-bottom))))
            f.write(struct.pack("<IffffI", int(rec.record[0]), *part.bounds, len(points)))
            f.write(points)
print(len(providers), "utilities by state,",len(zones),"ZIP codes")
