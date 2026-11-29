# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183

# Immutable base digests (TA013.2). Do not float on mutable tags alone.
ARG GOLANG_IMAGE=golang:1.27.4@sha256:5f1b98fa02fe396ebce2a0227a0e08309e11792915b9dd2e1f71053d7e7e6666
ARG RUNTIME_IMAGE=gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5

FROM ${GOLANG_IMAGE} AS build

WORKDIR /src

COPY go.mod go.sum ./
RUN GOTOOLCHAIN=local go mod download

COPY . .
RUN CGO_ENABLED=0 GOTOOLCHAIN=local go build -trimpath -ldflags="-s -w" \
    -o /out/lewo-temporal-server ./cmd/lewo-temporal-server \
 && CGO_ENABLED=0 GOTOOLCHAIN=local go build -trimpath -ldflags="-s -w" \
    -o /out/lewo-read-secret ./cmd/lewo-read-secret

# Distroless nonroot is UID/GID 65532. TLS private keys for the Temporal
# container MUST be readable by that exact numeric identity.
FROM ${RUNTIME_IMAGE}

COPY --from=build /out/lewo-temporal-server /usr/local/bin/lewo-temporal-server
COPY --from=build /out/lewo-read-secret /usr/local/bin/lewo-read-secret

USER 65532:65532
ENTRYPOINT ["/usr/local/bin/lewo-temporal-server"]
