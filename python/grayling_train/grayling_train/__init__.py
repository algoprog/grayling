"""Grayling's trainer: personalises the small model on what the person writes (PyTorch)."""
import os as _os

# The trainer shares its work out over the threads it is given (--threads). A BLAS library that starts its own threads for
# every product on top of that oversubscribes the processor. Each product runs on one thread unless the environment says otherwise; this has to happen before NumPy is first
# imported, which is why it is here (train.py imports this package first; its PyTorch threads are set with its own --threads and
# OMP_NUM_THREADS).
for _k in ('OPENBLAS_NUM_THREADS', 'MKL_NUM_THREADS', 'OMP_NUM_THREADS'):
    _os.environ.setdefault(_k, '1')
