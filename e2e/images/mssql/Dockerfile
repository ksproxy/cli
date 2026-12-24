# SQL Server 2022 for group m of the e2e tests (see e2e/driver/mssql.js). Its licence is Microsoft's; compose.yaml
# accepts it with ACCEPT_EULA=Y. The download here is the image of Microsoft, for linux/amd64 only.
FROM mcr.microsoft.com/mssql/server:2022-latest

COPY --chmod=0755 start.sh /opt/e2e/start.sh
COPY --chmod=0644 seed.sql /opt/e2e/seed.sql
CMD ["/opt/e2e/start.sh"]
