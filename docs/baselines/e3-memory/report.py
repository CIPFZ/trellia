"""从原始请求序列、A2 时间行、等待和容量采样重算 E3 结果。"""
from collections import defaultdict
import csv
import gzip
import json
from pathlib import Path
from statistics import median
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts/a2"))
import summary as a2

CASES = {"sprites": (1801800, 0, 0, 1001), "battle": (36628, 10048, 159448, 19),
         "paused": (45000, 14400, 212400, 25)}


def decode(events, labels):
    groups = defaultdict(list)
    fingerprints = defaultdict(set)
    labels = iter(labels)
    events = iter(events)
    inside = False
    for item in events:
        if item in (b"M131071", b"M131069"):
            assert next(events) == b"F"
            if item == b"M131071":
                assert not inside
                inside = True
                label, index = next(labels).split(",")
                assert int(index) == len(groups[label]) + (0 if label == "calibrate" else
                    601 if label in ("frame", "copy", "resort") else 1)
                seq = []
            else:
                assert inside
                inside = False
                if label == "calibrate":
                    assert seq == [b"M37", b"R101", b"F", b"C231", b"F"]
                if label in ("frame","mesh_1000") or label.startswith("paint_"):
                    fingerprints[label].add((seq.count(b"M72072"), tuple(int(e[1:]) for e in seq if e[:1]==b"R")))
                a = [int(x[1:]) for x in seq if x[:1] in (b"M", b"A", b"C")]
                r = [int(x[1:]) for x in seq if x[:1] == b"R"]
                f = seq.count(b"F")
                assert len(seq) == len(a)+len(r)+f
                groups[label].append((len(a), len(r), f, sum(a), sum(r), sum(a)+sum(r)))
        elif inside:
            seq.append(item)
    assert not inside and groups.pop("calibrate") == [(2, 1, 2, 268, 101, 369)]
    return groups, list(labels), fingerprints


def allocations(folder):
    costs = json.loads((folder / "observer_ns.json").read_text())
    print("label run count mean(alloc realloc free new_B realloc_B total_B) total_B(p50 p95 p99 max)")
    mesh = {}
    for case in [*CASES, "micro", "passes"]:
        batches = []
        for i in range(1, 4):
            name = f"{case}-{i}"
            def load(ext):
                return gzip.decompress((folder / f"{name}.{ext}.gz").read_bytes())
            groups, tail, signatures = decode(load("events").splitlines(), load("labels").decode().splitlines())
            if case in CASES:
                assert tail == ["#totals,"+",".join(map(str, CASES[case]))]
                assert set(groups) == {"frame", "resort", "copy"}
                assert all(len(g) == 1800 for g in groups.values())
                if case == "sprites":
                    print("frame M72072 count, realloc sizes",sorted(signatures["frame"]))
                print(name, *tail)
                print("frame sums", *(sum(x) for x in zip(*groups["frame"])))
            else:
                assert all(len(g) == 100 for g in groups.values())
                if case == "micro":
                    assert not any(map(sum, groups["empty"]))
                    assert len(groups) == 50
                    mesh[i] = signatures["mesh_1000"]
                    print("mesh_1000 M72072 count, realloc sizes", sorted(mesh[i]))
                    if i == 1:
                        print(*tail)
                else:
                    print("paint matches mesh realloc sequence and one M72072",
                          all(sig == {(1, sizes) for _, sizes in mesh[i]} for sig in signatures.values()))
                    assert set(groups) == {f"ui_{t}_{n}_{p}" for t in (0,1,5)
                                           for n in (1,2,4) for p in range(n)} | {
                        f"paint_1_{n}_{p}" for n in (1,2,4) for p in range(n)}
            assert not batches or groups.keys() == batches[0].keys()
            batches.append(groups)
        for label in batches[0]:
            for i, group in enumerate(batches, 1):
                rows = group[label]
                if case in CASES or i == 1 or rows != batches[0][label]:
                    print(case+"."+label, i, len(rows), *(round(sum(x)/len(rows), 3)
                          for x in zip(*rows)), *a2.distribution(x[-1] for x in rows))
            if case in CASES:
                print("median", case, label, *(round(median(sum(x[j] for x in batch[label])/1800
                    for batch in batches), 3) for j in range(6)))
        print("all_rows_identical", case, batches[0] == batches[1] == batches[2])
        times = [costs[f"{case}-{i}"] for i in range(1,4)]
        print("process_ms plain alloc", *(round(median(t[k] for t in times)/1e6, 3)
                                          for k in ("plain", "alloc")))


def retention(folder):
    released = json.loads((folder / "released.json").read_text())
    peaks = json.loads((folder / "peak_rss.json").read_text())
    assert set(peaks) == {f"{a}-{b}" for a in ("fixed", "grow") for b in ("take","keep")}
    for name, peak in peaks.items():
        rows = list(csv.DictReader((folder / f"{name}.csv").read_text().splitlines()))
        assert len(rows) == 55
        high = 0
        for i, r in enumerate(rows):
            phase = ("in","out")[i%2] if i < 54 else "drained"
            n = i//2
            expected = 1+min(n,26) if name.startswith("grow") else 1
            live = (16384 if n == 21 else 16) if phase == "in" else 0
            log = (16*n+(16384-16 if n>=21 else 0)) if name.endswith("keep") and n<27 else 0
            assert r.pop("phase") == phase
            x = {k:int(v) for k,v in r.items()}
            assert x["round"] == n and x["entities"] == x["draw"] == x["snapshot"] == live
            assert x["depth"] == 1+bool(live) and x["images"] == expected
            assert x["rgba"] == x["logical"] == 65536*expected
            assert x["queue"] == x["ecs"] == x["scene"] == 0 and x["log"] == log
            for key in ("draw","snapshot","ecs","queue","log","scene"):
                assert x[key+"_cap"] >= x[key]
            high = max(high, x["rss"])
            assert high == x["sampled_peak"] <= peak
        assert 0 < released[name]["rss"] <= peak
        print(name, "ecs_stride", released[name]["ecs_stride"],"rss_MiB out 0 20 21 26 drained peak drop",
              *(round(int(rows[i]["rss"])/2**20, 3) for i in (1,41,43,53,54)),round(peak/2**20,3),round(released[name]["rss"]/2**20,3))


def timed(folder):
    path = folder / "a2"
    a2.report(path)
    meta = json.loads((path / "runs.json").read_text())
    print("frame_us p50 p95 p99 max; RSS_MiB sample_median sample_peak full_peak")
    for case in CASES:
        data = []
        for i in range(1,4):
            key = f"{case}-{i}"
            frames = a2.read_rows(path / f"{key}.csv.gz")
            assert sum(x["commands"] for x in frames) == CASES[case][0]
            proc = a2.read_rows(path / f"{key}-proc.csv.gz")
            rss = [x["rss_bytes"] for x in proc]
            stats = [x/1000 for x in a2.distribution(x["frame_ns"] for x in frames)]
            stats.extend(x/2**20 for x in (median(rss),max(rss),meta["runs"][key]["peak_rss_bytes"]))
            data.append(stats)
            print(key, *(round(x,3) for x in stats))
        print(case,"median", *(round(median(x),3) for x in zip(*data)))
    print("wait seconds cpu_ms pkg irq start_MiB end_MiB peak_MiB wake_us")
    waits = []
    for i in range(1,4):
        r = json.loads((folder / f"wait/{i}.json").read_text())
        a,b = r["start"], r["end"]
        dt = b["ns"]-a["ns"]
        assert dt >= 60*10**9 and "tick=601 after60=661" in r["output"]
        assert "initial=18446744073709551615999999999 final=601 count=0" in r["output"]
        cpu = sum(b[k]-a[k] for k in ("user","system"))*r["mach_timebase"][0]/r["mach_timebase"][1]
        row = [dt/1e9,cpu/1e6,b["pkg"]-a["pkg"],b["irq"]-a["irq"],a["rss"]/2**20,
               b["rss"]/2**20,r["peak_rss"]/2**20,int(r["output"].split()[1][3:])/1000]
        waits.append(row)
        print(i, *(round(x,5) for x in row))
    print("median", *(round(median(x),5) for x in zip(*waits)))


if __name__ == "__main__":
    path = Path(sys.argv[1])
    timed(path)
    retention(path / "retain")
    allocations(path / "alloc")
