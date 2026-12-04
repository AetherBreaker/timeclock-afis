# The parity reference: SourceAFIS for Java 3.18.1 on eclipse-temurin:21 (x86_64 HotSpot). Built by harness/record.py.
FROM maven:3.9-eclipse-temurin-21 AS build
WORKDIR /build
COPY pom.xml .
COPY src src
RUN --mount=type=cache,target=/root/.m2 mvn -B -q -DskipTests package

FROM eclipse-temurin:21
COPY --from=build /build/target/recorder.jar /app/recorder.jar
COPY --from=build /build/target/lib /app/lib
ENTRYPOINT ["java", "-XX:MaxRAMPercentage=75", "-cp", "/app/recorder.jar:/app/lib/*", "timeclock.afis.recorder.Recorder"]
