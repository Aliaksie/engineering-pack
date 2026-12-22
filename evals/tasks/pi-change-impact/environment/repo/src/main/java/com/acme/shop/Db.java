package com.acme.shop;

public class Db {
    private final Writer writer;

    public Db(Writer writer) {
        this.writer = writer;
    }

    public void save(String line) {
        writer.write(line);
    }
}
