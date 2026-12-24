# syntax=docker/dockerfile:1

# Contract 04 replaces this stage with the Node build and must keep the stage name `build`
# and the `/dist/` output path.
FROM scratch AS build
COPY docker/web/placeholder/ /dist/

FROM nginx:alpine
COPY --from=build /dist/ /usr/share/nginx/html/
COPY docker/web/web.conf.template /etc/axon-web/web.conf.template
COPY --chmod=755 docker/web/30-axon-web.sh /docker-entrypoint.d/30-axon-web.sh
EXPOSE 8082
HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8082/config.json"]
