#!/usr/bin/env python3
"""Validate the public OpenAPI document and its local $ref pointers."""
import pathlib
import sys
import yaml

path = pathlib.Path(__file__).resolve().parent.parent / "docs" / "openapi.yaml"
doc = yaml.safe_load(path.read_text())
errors = []

if not str(doc.get("openapi", "")).startswith("3.1"):
    errors.append("openapi version must start with 3.1")
if not isinstance(doc.get("info"), dict) or not doc["info"].get("title") or not doc["info"].get("version"):
    errors.append("info.title and info.version are required")
paths = doc.get("paths")
if not isinstance(paths, dict) or not paths:
    errors.append("paths must be a non-empty mapping")
else:
    for required in [
        "/health",
        "/ready",
        "/api/v1/payments",
        "/api/v1/payments/{id}",
        "/api/v1/payments/{id}/capture",
        "/api/v1/payments/{id}/cancel",
        "/api/v1/payments/{id}/refunds",
        "/api/v1/checkout/{token}",
        "/api/v1/checkout/{token}/confirm",
        "/api/v1/analytics",
        "/api/v1/routing",
        "/api/v1/ops/reconciliation",
    ]:
        if required not in paths:
            errors.append(f"missing required path: {required}")
if not isinstance(doc.get("components", {}).get("securitySchemes"), dict):
    errors.append("components.securitySchemes is required")


def walk(node):
    if isinstance(node, dict):
        yield node
        for value in node.values():
            yield from walk(value)
    elif isinstance(node, list):
        for value in node:
            yield from walk(value)


def resolve(pointer):
    current = doc
    for part in pointer.lstrip("#/").split("/"):
        part = part.replace("~1", "/").replace("~0", "~")
        if not isinstance(current, dict) or part not in current:
            return None
        current = current[part]
    return current


for node in walk(doc):
    ref = node.get("$ref")
    if isinstance(ref, str):
        if not ref.startswith("#/"):
            errors.append(f"external $ref not allowed: {ref}")
        elif resolve(ref) is None:
            errors.append(f"unresolved $ref: {ref}")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
print(f"OpenAPI valid: {path.name}, openapi={doc['openapi']}, paths={len(paths)}, version={doc['info']['version']}")
