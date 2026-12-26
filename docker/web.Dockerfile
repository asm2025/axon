# syntax=docker/dockerfile:1

FROM node:26.15.0-slim AS build
ENV CI=true
WORKDIR /src/web
RUN npm install -g pnpm@12.30.1
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm run build && cp -r dist /dist && rm -f /dist/config.json

FROM nginx:alpine
COPY --from=build /dist/ /usr/share/nginx/html/
COPY docker/web/web.conf.template /etc/axon-web/web.conf.template
COPY --chmod=755 docker/web/30-axon-web.sh /docker-entrypoint.d/30-axon-web.sh
EXPOSE 8082
HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8082/config.json"]
