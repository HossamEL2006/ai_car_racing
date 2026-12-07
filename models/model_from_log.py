import re

INPUT_FILE = "./log/071226.log" # log file
OUTPUT_FILE = "./models/071226.model"
TOP_PER_GENERATION = 25
TARGET_COUNT = 1000

GEN_RE = re.compile(r"^Generation\s+(\d+)\s+winners:\s*$")
NET_RE = re.compile(r"^\d+(?::\d+)*:\S+$")


def parse_generations(path):
    """Return a list of (generation_number, [net_lines]) in file order."""
    generations = []
    current = None
    with open(path, "r", encoding="utf-8") as f:
        for raw in f:
            line = raw.strip()
            m = GEN_RE.match(line)
            if m:
                current = (int(m.group(1)), [])
                generations.append(current)
            elif current is not None and NET_RE.match(line):
                current[1].append(line)
    return generations


def collect_nets(generations, top_n, target):
    seen = set()
    nets = []
    # Loop backwards over generations (latest first)
    for gen_number, lines in reversed(generations):
        # Loop forwards over the best `top_n` nets
        for net in lines[:top_n]:
            # If we've already seen this net, skip it
            if net in seen:
                continue
            seen.add(net)
            nets.append(net)
            if len(nets) >= target:
                return nets
    return nets


def main():
    generations = parse_generations(INPUT_FILE)
    print(f"Parsed {len(generations)} generations")

    nets = collect_nets(generations, TOP_PER_GENERATION, TARGET_COUNT)

    if len(nets) < TARGET_COUNT:
        print(f"Warning: only {len(nets)} distinct nets found "
              f"(wanted {TARGET_COUNT}).")

    with open(OUTPUT_FILE, "w", encoding="utf-8") as f:
        f.write("\n".join(nets) + "\n")

    print(f"Wrote {len(nets)} nets to {OUTPUT_FILE}")


if __name__ == "__main__":
    main()
