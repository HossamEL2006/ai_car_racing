import base64
import struct
import torch
import torch.nn as nn


class NeuroevolutionNN(nn.Module):
    def __init__(self, architecture: list[int]):
        super().__init__()
        self.layers = nn.ModuleList(
            [
                nn.Linear(in_features, out_features)
                for in_features, out_features in zip(
                    architecture[:-1], architecture[1:]
                )
            ]
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        # Matches the Rust implementation: every layer applies a sigmoid activation
        for layer in self.layers:
            x = torch.sigmoid(layer(x))
        return x

    def to_ascii(self) -> str:
        in_dims = [layer.in_features for layer in self.layers]
        out_dim = self.layers[-1].out_features
        architecture = in_dims + [out_dim]
        arch_str = ":".join(str(dim) for dim in architecture)

        byte_chunks: list[bytes] = []
        with torch.no_grad():
            for layer in self.layers:
                # Transpose (out_dim, in_dim) -> (in_dim, out_dim) to match Rust row-major layout
                rust_weights = (
                    layer.weight.detach().cpu().T.contiguous().numpy().reshape(-1)
                )
                rust_biases = layer.bias.detach().cpu().numpy().reshape(-1)

                byte_chunks.append(struct.pack(f"<{len(rust_weights)}f", *rust_weights))
                byte_chunks.append(struct.pack(f"<{len(rust_biases)}f", *rust_biases))

        raw_bytes = b"".join(byte_chunks)
        b64_str = base64.b64encode(raw_bytes).decode("ascii")
        return f"{arch_str}:{b64_str}"


def parse_ascii_nn(ascii_str: str) -> NeuroevolutionNN:
    ascii_str = ascii_str.strip()

    # Handle optional "#nobias" prefix
    if ascii_str.startswith("#nobias"):
        has_biases = False
        ascii_str = ascii_str[len("#nobias") :].lstrip(":")
    else:
        has_biases = True

    parts = ascii_str.split(":")
    architecture = [int(dim) for dim in parts[:-1]]
    b64_payload = parts[-1]

    raw_bytes = base64.b64decode(b64_payload)
    model = NeuroevolutionNN(architecture)

    offset = 0
    with torch.no_grad():
        for layer, (in_dim, out_dim) in zip(
            model.layers, zip(architecture[:-1], architecture[1:])
        ):
            # 1. Read weights
            # Rust ndarray stores 2D arrays in row-major order with shape (in_dim, out_dim).
            # PyTorch nn.Linear stores weights with shape (out_dim, in_dim), so we transpose (.T).
            weight_count = in_dim * out_dim
            weight_bytes = raw_bytes[offset : offset + weight_count * 4]
            weights = struct.unpack(f"<{weight_count}f", weight_bytes)
            offset += weight_count * 4

            weight_tensor = torch.tensor(weights, dtype=torch.float32).reshape(
                in_dim, out_dim
            )
            layer.weight.copy_(weight_tensor.T)

            # 2. Read biases (or zero them out if #nobias)
            if has_biases:
                bias_bytes = raw_bytes[offset : offset + out_dim * 4]
                biases = struct.unpack(f"<{out_dim}f", bias_bytes)
                offset += out_dim * 4
                layer.bias.copy_(torch.tensor(biases, dtype=torch.float32))
            else:
                layer.bias.zero_()

    return model


def load_networks_from_file(filepath: str) -> list[NeuroevolutionNN]:
    networks = []
    with open(filepath, "r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:  # Skip empty lines
                networks.append(parse_ascii_nn(line))
    return networks


if __name__ == "__main__":
    # Load all neural networks from your text file into a Python list
    nn_list = load_networks_from_file("../models/071226.model")

    print(f"Loaded {len(nn_list)} neural networks.")

    # Quick verification pass on the first network
    if nn_list:
        first_nn = nn_list[0]
        in_features = first_nn.layers[0].in_features
        dummy_input = torch.randn(1, in_features)
        output = first_nn(dummy_input)
        print(
            f"Network 0 architecture: {[l.in_features for l in first_nn.layers] + [first_nn.layers[-1].out_features]}"
        )
        print(f"Sample output shape: {output.shape}")
