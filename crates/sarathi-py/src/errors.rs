// SPDX-License-Identifier: Apache-2.0
//! The exceptions.

use pyo3::create_exception;
use pyo3::exceptions::PyException;

create_exception!(
    sarathi,
    SarathiError,
    PyException,
    "The base of Sarathi's exceptions."
);
create_exception!(
    sarathi,
    SessionBusy,
    SarathiError,
    "A turn of the session is still running."
);
create_exception!(
    sarathi,
    SchemaError,
    SarathiError,
    "A function cannot be a tool as it is written."
);
create_exception!(
    sarathi,
    ToolError,
    SarathiError,
    "Raise it in a tool: the model reads exactly its text."
);
create_exception!(
    sarathi,
    TurnError,
    SarathiError,
    "`ask` got no finished turn; `outcome` says how it ended."
);
