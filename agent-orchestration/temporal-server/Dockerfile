# syntax=docker/dockerfile:1.7

# Immutable base digests (TA013.2). Do not float on mutable tags alone.
ARG GOLANG_IMAGE=golang:1.26.4@sha256:f96cc555eb8db430159a3aa6797cd5bae561945b7b0fe7d0e284c63a3b291609
ARG RUNTIME_IMAGE=gcr.io/distroless/static-debian12:nonroot@sha256:f5b485ea962d9bd1186b2f6b3a061191539b905b82ec395de78cbfae51f20e35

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
