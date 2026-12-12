import torch
import torch.nn as nn
from neuralnet import NeuroevolutionNN, load_networks_from_file
from tqdm import tqdm


def distill_networks(
    teachers: list[NeuroevolutionNN],
    student_architecture: list[int] | None = None,
    steps: int = 1000,
    batch_size: int = 256,
    lr: float = 1e-2,
    input_dist: str = "uniform",
    device: torch.device | str | None = None,
) -> NeuroevolutionNN:
    """
    Distill a list of RustNeuralNetwork teachers into a single RustNeuralNetwork student.

    Args:
        teachers: Non-empty list of RustNeuralNetwork instances sharing the same input/output dims.
        student_architecture: Layer sizes for the student. Defaults to matching the first teacher.
        steps: Number of gradient update steps.
        batch_size: Synthetic input samples per training step.
        lr: Adam optimizer learning rate.
        input_dist: "uniform" for U(0, 1) or "normal" for N(0, 1) synthetic inputs.
        device: Target device ("cpu", "cuda", etc.). Auto-selects from the first teacher if None.
    """
    if not teachers:
        raise ValueError("`teachers` must contain at least one network.")

    if device is None:
        device = next(teachers[0].parameters()).device
    else:
        device = torch.device(device)

    in_dim = teachers[0].layers[0].in_features
    out_dim = teachers[0].layers[-1].out_features

    if student_architecture is None:
        in_dims = [layer.in_features for layer in teachers[0].layers]
        student_architecture = in_dims + [out_dim]

    # Freeze all teacher networks and move them to target device
    for teacher in teachers:
        teacher.to(device)
        teacher.eval()
        for param in teacher.parameters():
            param.requires_grad_(False)

    student = NeuroevolutionNN(student_architecture).to(device)
    student.train()

    optimizer = torch.optim.Adam(student.parameters(), lr=lr)
    criterion = nn.MSELoss()

    for _ in tqdm(range(steps)):
        if input_dist == "uniform":
            x = torch.rand(batch_size, in_dim, device=device)
        elif input_dist == "normal":
            x = torch.randn(batch_size, in_dim, device=device)
        else:
            raise ValueError(
                f"Unsupported `input_dist`: {input_dist!r}. Use 'uniform' or 'normal'."
            )

        # Average predictions across all teacher networks
        with torch.no_grad():
            teacher_preds = torch.stack([teacher(x) for teacher in teachers], dim=0)
            target = teacher_preds.mean(dim=0)

        optimizer.zero_grad()
        student_pred = student(x)
        loss = criterion(student_pred, target)
        loss.backward()
        optimizer.step()

    student.eval()
    return student


if __name__ == "__main__":
    teachers = load_networks_from_file("../models/071226.model")
    student = distill_networks(
        teachers,
        steps=3000,
        batch_size=256,
        student_architecture=[20, 10, 10, 10, 10, 5],
        lr=1e-3,
        input_dist="normal",
        device="cpu",
    )

    student_ascii = student.to_ascii()
    print(student_ascii)

    with open("../models/071226_distilled.model", "w", encoding="utf-8") as f:
        f.write(student_ascii + "\n")
